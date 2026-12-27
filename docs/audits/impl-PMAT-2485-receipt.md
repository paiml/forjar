# Implementation receipt — PMAT-2485 — release 1.38.0

verdict: PASS for the versions and texts as measured below; the review of this head was still to come when this was written.

## Identity

- ticket PMAT-2485 (forjar#2485); pull request #2477; kind: docs.

## Falsifier

- Gate H: 5 of 5 behaviours of the changelog have a row in `crux-1.38.0.md`.
- Two builds, 1.37.0 and this one, on a file that drifted and an unsafe `on_drift`: `drift --auto-remediate` repairs and exits 1 with 1.37.0, repairs nothing and exits 3 now; `agent --auto-apply` repairs and exits 0, then repairs nothing and exits 3.
- As root in a mount and process namespace of its own: a clone that came back is removed by the next `apply`, and left alone with `policy.tripwire: false`. `agent --pull --auto-apply` keeps it, repairs the other resources and ends. `watch --apply` leaves it and reports no failure.

## Not measured

- Gates A, E and T need GraphQL, which was not available. `docs/roadmaps/releases.yaml` has no rows from 1.34.3 on; that is repaired after this release.

IMPL-PMAT-2485-RECEIPT-END
