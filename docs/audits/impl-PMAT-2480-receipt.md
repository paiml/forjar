# Implementation receipt — PMAT-2480 — back to bashrs 7.4.2

verdict: PASS for the change as written; an independent review was not done when this was written.

## Identity

- ticket PMAT-2480 (forjar#2480); kind: code. Reverts #2474.
- The nine files that #2474 changed are byte for byte those of v1.37.0.

## Review

- REVIEW PASS on [#2481](https://github.com/paiml/forjar/pull/2481#issuecomment-8119589712), head `935020a1`, written after this receipt and before the merge. No quorum record exists.

## Falsifier

- `git diff v1.37.0 -- <the nine files>` prints nothing.
- Library tests: 16429 passed, 0 failed (with the change of PMAT-2478 on top).
- Integration programs: 87 of 91 passed as root. Two have one test each that only root fails. Two need commits that a shallow clone does not have.
- `cargo deny check advisories`: ok.

## Not measured

- The recipes of the review of #2477 were not run again here; they are not in this repository.

IMPL-PMAT-2480-RECEIPT-END
