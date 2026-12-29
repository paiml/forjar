# Implementation receipt — PMAT-2524 — open rows that name closed issues

verdict: PASS for the part listed here; the rows for the other open issues follow in a second pull request.

## Identity

- ticket PMAT-2524 (forjar#2524); kind: docs. Written on 2026-12-28, before the merge.

## What changed

- 42 rows of `docs/roadmaps/roadmap.yaml` were `planned` or `inprogress` while their issue was closed. Each has the state GitHub shows: 37 closed as completed are `completed`, 5 closed as not planned are `cancelled`. Whether each issue was closed rightly was not looked at again.
- GH-620 and GH-712 carry the release their issue is planned for.
- PMAT-2524 to PMAT-2527 have rows with the label `release:v1.40.0`.
- The open milestones lost the `v` in front of their number: CB-2115 wants a row to equal the title, and CB-2114 refuses a `v`.

## Measured

pmat 3.76.0 on `732a9638` and on this change. GitHub's data was read over REST and handed to pmat, because GraphQL is refused in this environment.

| check | before | after | limit |
|---|---|---|---|
| CB-2112 | 63 | 21 | 35 |
| CB-2114 | 72 | 28 | 34 |
| CB-2115 | 109 | 63 | 43 |

CB-2115 stays over its limit until the other open issues have rows.

IMPL-PMAT-2524-RECEIPT-END
