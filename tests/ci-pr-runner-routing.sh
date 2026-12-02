#!/bin/sh
# ORDER 146: PR checks in lint.yml run on the general pool (tier2); clean-room is kept
# for release, tag, publish and sign jobs. Fails red on any violation.
#   1. Every runs-on / runner value in a pull_request-triggered workflow is
#      evaluated: a clean-room arm is allowed only when guarded by
#      `github.event_name != 'pull_request' && fromJSON(...)`. No job is
#      exempt by name; expression arms are not exempt.
#   2. The sovereign-ci caller in ci.yml keeps the pinned clean-room literal for
#      every event: its provenance job and docker lint need clean-room (see ci.yml).
#   3. Release jobs keep clean-room by name (build-binaries: every runner line).
# Usage: ci-pr-runner-routing.sh [workflows-dir]   (fixtures: tests/fixtures/ci-routing/)
set -eu

W="${1:-.github/workflows}"
fail=0

# Strip the one allowed guarded arm, then look for clean-room in what is left.
guard='github.event_name != .pull_request. && fromJSON\\([^)]*\\)'
for f in "$W"/*.yml; do
  grep -q '^  pull_request:' "$f" || continue
  bad=$(awk -v g="$guard" '
    /^jobs:/ { injobs = 1; next }
    injobs && /^  [A-Za-z0-9_-]+:$/ { job = $1; sub(/:$/, "", job) }
    /^[[:space:]]*#/ { next }
    /runs-on:|runner:/ {
      line = $0
      gsub(g, "", line)
      if (line ~ /clean-room/) print NR ": " job ": " $0
    }
  ' "$f")
  if [ -n "$bad" ]; then
    echo "FAIL pr-clean-room $f"
    echo "$bad"
    fail=1
  fi
done

ci="$W/ci.yml"
rl=$(grep -n '^ *runs_on:' "$ci" | head -n 1 || true)
case "$rl" in
  *"runs_on: '[\"self-hosted\",\"clean-room\",\"X64\"]'"*) ;;
  *) echo "FAIL caller-runs_on $ci: want the pinned clean-room literal (provenance + docker lint); got: $rl"; fail=1 ;;
esac

# job minimum of clean-room runner lines (comments excluded)
rel="$W/release.yml"
for jm in verify:1 create-release:1 build-binaries:4 checksums:1 dist-artifacts:1 publish-release:1; do
  j=${jm%%:*}; min=${jm##*:}
  n=$(awk -v j="$j" '
    /^jobs:/ { injobs = 1; next }
    injobs && /^  [A-Za-z0-9_-]+:$/ { job = $1; sub(/:$/, "", job) }
    /^[[:space:]]*#/ { next }
    job == j && /runs-on:|runner:/ && /clean-room/ { c++ }
    END { print c + 0 }
  ' "$rel")
  if [ "$n" -lt "$min" ]; then
    echo "FAIL release-keeps-clean-room $rel: job $j has $n clean-room runner lines, need $min"
    fail=1
  fi
done

if [ "$fail" -eq 0 ]; then
  echo "PASS ci-pr-runner-routing"
fi
exit "$fail"
