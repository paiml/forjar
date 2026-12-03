#!/bin/sh
# ORDER 146 / #1549: PR runner routing. The check is Rust (tests/falsification_pr_runner_routing),
# which parses every workflow with a YAML parser and fails closed on anything it cannot judge.
# This script is a thin wrapper: no argument checks .github/workflows; --selftest runs the fixtures.
set -eu
root="$(cd "$(dirname "$0")/.." && pwd)"
if [ "${1:-}" = --selftest ]; then
  cd "$root" && cargo test -q --test falsification_pr_runner_routing
  echo "PASS ci-pr-runner-routing selftest"
  exit 0
fi
dir="${1:-$root/.github/workflows}"
case "$dir" in /*) ;; *) dir="$root/$dir" ;; esac
cd "$root" && PR_ROUTING_DIR="$dir" cargo test -q --test falsification_pr_runner_routing workflows_dir_is_green
echo "PASS ci-pr-runner-routing"
