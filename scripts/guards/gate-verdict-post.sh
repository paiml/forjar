#!/bin/sh
# gate-verdict-post.sh -- the verdict step of .github/workflows/gate-verdict.yml (GATE-TRUTH-001 A).
# Reads the state file the collect step wrote and posts one verdict on the head commit.
# Four states: PASS, DEFECT, INFRA (from gate-verdict.sh) and UNMEASURED (a read gap, C22).
#   state DECIDE: run gate-verdict.sh on the collected files and post PASS/DEFECT/INFRA on SHA.
#   state UNMEASURED: post error on SHA (blocking, no waiver, never rerun).
#   any other state (WAIT, absent): exit 0, nothing posted.
# Exit code: 0 once the PR commit status is confirmed on SHA (so workflow_run never pollutes
# default-branch main check-runs with PR-level DEFECT/INFRA/UNMEASURED); non-zero only on
# errors of the API: status post, read of the pull requests, rerun.
# env: RUNNER_TEMP, REPO, SHA, PR_NUMBER, GITHUB_STEP_SUMMARY, GITHUB_OUTPUT; gh on PATH.
HERE=$(cd "$(dirname "$0")" && pwd)
T=$RUNNER_TEMP
state=$(cat "$T/state" 2>/dev/null)
if [ "$state" = DECIDE ]; then
  # the script's results contract: a job conclusion per line; a skipped or neutral job is not counted; a cancelled or missing job is INFRA
  verdict=$(sh "$HERE/gate-verdict.sh" "$T/results.txt" "$T/failed.log" "$T/changed.txt" "$T/runs-verdict.txt") && rc=0 || rc=$?
  case $verdict in
    PASS|DEFECT|INFRA) ;;
    *) echo "GATE-VERDICT: unexpected verdict '$verdict' from gate-verdict.sh (rc=$rc)"; exit 1 ;;
  esac
  # C22: no changed path (the head is already in the base, or the diff is empty) cannot name a DEFECT, so a
  # verdict other than PASS is a read gap: UNMEASURED, never INFRA. A PASS with no changed paths stands.
  # "no path" means no non-blank line: a file holding only a newline is empty too
  if [ "$verdict" != PASS ] && ! grep -q '[^[:space:]]' "$T/changed.txt" 2>/dev/null; then state=UNMEASURED; fi
fi
# UNMEASURED (C22): no base or no changed paths. Posted as error (still blocking, no waiver), never INFRA, never rerun
if [ "$state" = UNMEASURED ]; then
  echo "GATE-VERDICT: UNMEASURED (PR #$PR_NUMBER, $SHA)" >> "$GITHUB_STEP_SUMMARY"
  echo "GATE-VERDICT: UNMEASURED (PR #$PR_NUMBER, $SHA)"
  echo "verdict=UNMEASURED" >> "$GITHUB_OUTPUT"
  posted=$(gh api --method POST "repos/$REPO/statuses/$SHA" -f state=error -f context=gate-verdict \
    -f "description=GATE-VERDICT: UNMEASURED (PR #$PR_NUMBER)" -q .state 2>/dev/null) || posted=""
  if [ "$posted" != error ]; then echo "GATE-VERDICT: status on $SHA not confirmed (wanted error, got '$posted')"; exit 1; fi
  exit 0
fi
if [ "$state" != DECIDE ]; then exit 0; fi
echo "GATE-VERDICT: $verdict (PR #$PR_NUMBER, $SHA)" >> "$GITHUB_STEP_SUMMARY"
echo "GATE-VERDICT: $verdict (PR #$PR_NUMBER, $SHA)"
echo "verdict=$verdict" >> "$GITHUB_OUTPUT"
# publish on the head commit: success PASS, failure DEFECT, error INFRA; the posted state must read back
case $verdict in PASS) st=success ;; DEFECT) st=failure ;; *) st=error ;; esac
posted=$(gh api --method POST "repos/$REPO/statuses/$SHA" -f state="$st" -f context=gate-verdict \
  -f "description=GATE-VERDICT: $verdict (PR #$PR_NUMBER)" -q .state 2>/dev/null) || posted=""
if [ "$posted" != "$st" ]; then echo "GATE-VERDICT: status on $SHA not confirmed (wanted $st, got '$posted')"; exit 1; fi
if [ "$verdict" = PASS ]; then exit 0; fi
# INFRA: on the newest commit the first attempt of each failed or cancelled run is re-run once; a second INFRA stops after posting error on SHA
if [ "$verdict" = INFRA ]; then
  rerun=$(awk -F'\t' '$6 == 1 && ($5 == "failure" || $5 == "cancelled" || $5 == "timed_out") { print $2 }' "$T/runs.txt")
  if [ -n "$rerun" ]; then
    # a replaced commit is never re-run: the old run would share the concurrency group of the
    # new head and cancel it. Only the newest commit of an open pull request gets its one re-run
    heads=$(gh api "repos/$REPO/commits/$SHA/pulls" -q '.[] | .state + " " + .head.sha' 2>/dev/null) || {
      echo "GATE-VERDICT: the pull requests of $SHA could not be read; nothing re-run"; exit 1; }
    if ! printf '%s\n' "$heads" | grep -Fqx "open $SHA"; then
      echo "GATE-VERDICT: $SHA is not the newest commit of an open pull request; nothing re-run"; exit 0
    fi
    for id in $rerun; do
      concl=$(awk -F'\t' -v id="$id" '$2 == id { print $5 }' "$T/runs.txt")
      # a cancelled run has no failed jobs for --failed to pick: re-run it whole
      if { [ "$concl" = cancelled ] && gh run rerun "$id" --repo "$REPO"; } ||
         { [ "$concl" != cancelled ] && gh run rerun "$id" --repo "$REPO" --failed; }; then
        echo "GATE-VERDICT: INFRA, re-running run $id once; the rerun's completion decides"
      else
        # a rerun refused because the run is already queued or running is not a failure: WAIT
        st=$(gh api "repos/$REPO/actions/runs/$id" -q .status 2>/dev/null || true)
        case $st in
          queued|in_progress|waiting|requested|pending)
            echo "GATE-VERDICT: run $id already re-running ($st); WAIT for it" ;;
          *)
            echo "GATE-VERDICT: rerun of run $id failed"; exit 1 ;;
        esac
      fi
    done
    exit 0
  fi
fi
# PR verdict is already confirmed on $SHA via commit status `gate-verdict`; exit 0 so
# workflow_run does not mark default-branch main red for a PR-level DEFECT/INFRA.
exit 0
