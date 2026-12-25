#!/usr/bin/env bash
# behavior.yml: is there anything for a release binary to run?
#
# Prints `build=true` or `build=false`, for $GITHUB_OUTPUT.
#
# The job runs `forjar test` over tests/**/*.spec.yaml. With no such file it
# runs nothing, and its release build (about 12 minutes) fed nothing. The newest
# commit of main is still compiled in release by the other workflows (proofs.yml
# `ledger-replay`, ci.yml `dogfood-surface`). A commit whose waiting runs are
# replaced by a newer merge is not compiled on its own any more.
#
# false ONLY for a push with no spec. A spec file, a manual run, an unknown or
# empty event all build.
#
# The glob below is the run step's glob, with the same shell options.
set -euo pipefail

decide() {
  local event="$1"
  shopt -s nullglob
  local specs=(tests/**/*.spec.yaml)
  if [ "$event" = push ] && [ "${#specs[@]}" -eq 0 ]; then
    echo "build=false"
  else
    echo "build=true"
  fi
}

self_test() {
  local script root bad=0 n=0
  script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/$(basename "${BASH_SOURCE[0]}")"
  # Under RUNNER_TEMP the runner clears these trees itself; nothing is removed here.
  root="$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/behavior-gate.XXXXXX")"
  mkdir -p "$root/none/tests" "$root/one/tests/behavior"
  : >"$root/one/tests/behavior/a.spec.yaml"

  expect() { # case-dir event wanted
    local got
    n=$((n + 1))
    got="$(cd "$root/$1" && bash "$script" "$2")"
    if [ "$got" != "build=$3" ]; then
      echo "FAIL: $1 tree, event '$2': got $got, want build=$3" >&2
      bad=1
    fi
  }

  expect none push false
  expect one push true
  expect none workflow_dispatch true
  expect none "" true
  if [ "$bad" -ne 0 ]; then
    return 1
  fi
  echo "behavior-needs-build self-test: $n cases passed"
}

if [ "${1-}" = --self-test ]; then
  self_test
else
  decide "${1-}"
fi
