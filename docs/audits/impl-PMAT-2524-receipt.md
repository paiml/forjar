# Implementation receipt — PMAT-2524 — open rows that name closed issues

verdict: PASS; the three counts are at or below their limits.

## Identity

- ticket PMAT-2524 (forjar#2524); kind: docs. Written on 2026-12-28, before the merge.

## What changed

- 43 rows of `docs/roadmaps/roadmap.yaml` were `planned` or `inprogress` while their issue was closed. Each has the state GitHub shows: 38 closed as completed are `completed`, 5 closed as not planned are `cancelled`. Whether each issue was closed rightly was not looked at again.
- GH-620 and GH-712 carry the release their issue is planned for.
- PMAT-2524 to PMAT-2527 have rows.
- 18 open issues that had no row have one (second pull request).
- The open milestones lost the `v` in front of their number: CB-2115 wants a row to equal the title, and CB-2114 refuses a `v`.

## Measured

pmat 3.76.0 on `3ae98eb8` and on this change. GitHub's data was read over REST and handed to pmat, because GraphQL is refused in this environment.

| check | before | first part | with the 18 rows | limit before | limit now |
|---|---|---|---|---|---|
| CB-2112 | 64 | 21 | 21 | 35 | 21 |
| CB-2114 | 73 | 28 | 29 | 34 | 29 |
| CB-2115 | 105 | 61 | 43 | 43 | 43 |

IMPL-PMAT-2524-RECEIPT-END
