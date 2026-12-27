# Implementation receipt — PMAT-1836 — examples-validate runs on pull requests

verdict: PASS for the wiring described here; no independent review of #2470 is recorded.

## Identity

- ticket PMAT-1836 (forjar#1836), pull requests #2470 (`6db362c0`), #2473 (`f889758d`) and the one that adds this line; kind: ci. Written on 2026-12-27.

## Falsifier

- `falsification_ci_light_jobs_are_hardened` refuses a workflow in which the job runs only on main.
- Checks on the pull request: 14 passed, 11 skipped. The CI run on the merged commit was cancelled; on the next commit of main (`3a6121d4`) CI passed.

## Not measured

- No comment or review was on the pull request when it was merged, and no quorum record exists for it.
- `arm64-smoke` and `alias-map-guard` still run only on main; they were red there 3 and 0 times in the 61 red runs counted from 2026-12-12 to 2026-12-27.

## Third part (2026-12-27): the tests that only main ran

- `ci / test`, `dogfood-guards`, `doctests` and `no-default-features` run on every pull request that touches code. `ci / test` is part of `ci`, so `gate` waits for it; the other three show red and do not block.
- `dogfood-guards` also runs the two targets of `spot-labels-guard`, which stays on main as it is.
- `a_pull_request_runs_the_tests_that_main_runs` fails on the workflow as it was and passes on the new one.

IMPL-PMAT-1836-RECEIPT-END
