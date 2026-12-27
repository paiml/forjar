# Implementation receipt — PMAT-1836 — examples-validate runs on pull requests

verdict: PARTIAL, one part of the ticket is done; no independent review is recorded.

## Identity

- ticket PMAT-1836 (forjar#1836), which stays open; pull request #2470 (`6db362c0`); kind: ci. Written on 2026-12-27, after the merge.

## Falsifier

- `falsification_ci_light_jobs_are_hardened` refuses a workflow in which the job runs only on main.
- Checks on the pull request: 14 passed, 11 skipped. The CI run on the merged commit was cancelled; on the next commit of main (`3a6121d4`) CI passed.

## Not measured

- No comment or review was on the pull request when it was merged, and no quorum record exists for it.
- `ci / test`, the doctests, `dogfood-surface` and `arm64-smoke` still run only on main.

IMPL-PMAT-1836-RECEIPT-END
