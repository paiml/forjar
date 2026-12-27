# Implementation receipt — PMAT-1082 — gate speed and correctness, the part in 1.39.0

verdict: PARTIAL — the changes below are in; the ticket is a master and stays open.

## Identity

- ticket PMAT-1082 (forjar#1082); kind: ci. Written on 2026-12-27.

## What went in

- #2475 (`739fd926`): the Coverage job checks out the whole history. Two tests of gate T had failed there on every tag from v1.35.1 to v1.38.0.
- #2471 (`39d7a396`): no bashrs error is left in five helper scripts (gate B, arm 4b).
- `--workspace --locked` in the Coverage job. Run [52125393489](https://github.com/paiml/forjar/actions/runs/52125393489), the first with the whole history, has no failed test and measures 94.05 % of the lines, below the floor of 95 %. It counts the lines of `crates/forjar-contracts` and does not run the tests of that crate, so its files show 0 %. Gate F runs them: 96.84 % for 1.38.0. The floor is unchanged.

## Falsifier

- `the_coverage_job_runs_the_tests_of_every_crate_it_counts`: fails on the workflow as it was, passes on the new one.

## Review

- #2475 and #2471 each have a REVIEW PASS for the merged head on the pull request. No quorum record exists.

## Not measured

- A green Coverage run of the workflow. It needs one manual run on main after the merge.

IMPL-PMAT-1082-RECEIPT-END
