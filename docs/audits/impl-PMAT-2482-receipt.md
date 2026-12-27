# Implementation receipt — PMAT-2482 — the macOS lint builds in its own folder

verdict: PASS for the change as merged; the nightly run on main had not run yet when this was written.

## Identity

- ticket PMAT-2482 (forjar#2482), opened after the merge of #2467 (`f21f1116`); kind: ci. Written on 2026-12-27, after the merge.

## Falsifier

- Run [52073587691](https://github.com/paiml/forjar/actions/runs/52073587691) of `Lint (macOS)` on the branch: success. The nightly run before the change had failed.
- Checks on the pull request: 10 passed, 12 skipped. CI, Proofs, MSRV and Lint on the merged commit: success.

## Review

- Two independent readings of `ba0c74c5`, the head that was merged, one of them adversarial: both PASS. The author of #2467 [reported them after the merge](https://github.com/paiml/forjar/pull/2477#issuecomment-8120611371); the pull request itself shows no review, and no quorum record exists.

## Not measured

- The nightly run on main, due on 28 December.

IMPL-PMAT-2482-RECEIPT-END
