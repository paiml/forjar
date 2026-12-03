#!/bin/sh
# gate-verdict-base.sh -- C22 (spot audit, job 144334172322). Prints the base branch for the PR diff
# that gate-verdict.sh reads, so a head commit with no PR never leaves the base empty.
# The first source that names a base wins:
#   1. EVENT_BASE      workflow_run.pull_requests[0].base.ref (no API read)
#   2. PULLS           repos/REPO/commits/SHA/pulls, first PR's base.ref
#   3. DEFAULT         repos/REPO default_branch (a valid merge base for a PR head with no PR)
# usage: gate-verdict-base.sh EVENT_BASE SHA REPO
# exit: 0 base printed on stdout; 1 UNMEASURED (no source named a base): the reason goes to stderr.
# A caller that gets exit 1 must report UNMEASURED, never INFRA: no base is a read gap, not a fault.
if [ "$#" -ne 3 ]; then
  echo "usage: gate-verdict-base.sh EVENT_BASE SHA REPO" >&2
  exit 1
fi
EVENT_BASE=$1
SHA=$2
REPO=$3
if [ -n "$EVENT_BASE" ]; then
  printf '%s\n' "$EVENT_BASE"
  exit 0
fi
# an empty PR array has no .[0]: `// empty` makes that the empty string, and the literal null is no PR either
if ! PULLS=$(gh api "repos/$REPO/commits/$SHA/pulls" -q '.[0].base.ref // empty' 2>/dev/null); then
  echo "UNMEASURED: the commit's pull requests could not be read (no fallback on a failed read)" >&2
  exit 1
fi
if [ -n "$PULLS" ] && [ "$PULLS" != null ]; then
  printf '%s\n' "$PULLS"
  exit 0
fi
if ! DEFAULT=$(gh api "repos/$REPO" -q .default_branch 2>/dev/null); then
  echo "UNMEASURED: the default branch could not be read" >&2
  exit 1
fi
if [ -n "$DEFAULT" ] && [ "$DEFAULT" != null ]; then
  printf '%s\n' "$DEFAULT"
  exit 0
fi
echo "UNMEASURED: no base ref from the event, the commit's pull requests, or the default branch" >&2
exit 1
