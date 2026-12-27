# Implementation receipt — PMAT-2514 — release 1.39.0

verdict: PARTIAL, the versions and texts are written and measured as below; the review, the merge and the tag were still to come when this was written.

## Identity

- ticket PMAT-2514 (forjar#2514); kind: docs. Written on 2026-12-27.

## Falsifier

- Gate H: 14 of 14 behaviours of the changelog have a row in `crux-1.39.0.md`.
- Two builds, 1.38.0 and this one, on the same files for 13 of the 14 behaviours; the numbers are in that file. For the race about a stale lock there is a unit test only.

## What it found

- The note about `pepita` with `state: absent` said too much: a resource that names no part to remove still fails, on purpose. The note says so now.

IMPL-PMAT-2514-RECEIPT-END
