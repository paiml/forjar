#!/bin/sh
# gate-verdict-base.sh -- C22 (spot audit, job 144334172322). Prints the base branch for the PR diff
# that gate-verdict.sh reads, so a head commit with no PR never leaves the base empty.
# The first non-empty source wins:
#   1. EVENT_BASE    workflow_run.pull_requests[0].base.ref
#   2. PULLS_BASE    repos/REPO/commits/SHA/pulls, .[0].base.ref
#   3. DEFAULT_BRANCH the repository's default branch (always a valid merge base for a PR head)
# usage: gate-verdict-base.sh EVENT_BASE PULLS_BASE DEFAULT_BRANCH
# exit: 0 base printed on stdout; 1 UNMEASURED (no source named a base): the reason goes to stderr.
# A caller that gets exit 1 must report UNMEASURED, never INFRA: no base is a read gap, not a fault.
if [ "$#" -ne 3 ]; then
  echo "usage: gate-verdict-base.sh EVENT_BASE PULLS_BASE DEFAULT_BRANCH" >&2
  exit 1
fi
for b in "$1" "$2" "$3"; do
  if [ -n "$b" ]; then
    printf '%s\n' "$b"
    exit 0
  fi
done
echo "UNMEASURED: no base ref from the event, the commit's pull requests, or the default branch" >&2
exit 1
