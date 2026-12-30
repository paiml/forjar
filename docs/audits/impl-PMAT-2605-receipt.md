# Implementation receipt — PMAT-2605 — release 1.40.0

verdict: PARTIAL, the versions and texts are written and verified as below; the review, the merge and the tag were still to come when this was written.

## Identity

- ticket PMAT-2605 (forjar#2605); kind: docs. Written on 2026-12-30.

## Falsifier

- Gate H (`scripts/dogfood/crux-reconcile.sh`): 6 of 6 behaviours of the `[1.40.0]` changelog have a reconciled row in `docs/audits/crux-1.40.0.md`, each naming >= 3 of the 28 surveyed systems.
- Lockfile parity (`cargo metadata --locked --format-version 1`): `Cargo.toml`, `crates/forjar-local/Cargo.toml`, and `Cargo.lock` agree on `1.40.0`.

## What it found

- All six `[1.40.0]` behaviour bullets reconcile cleanly against the 28-system roster and cite existing test/source evidence in `0b549eec`.

IMPL-PMAT-2605-RECEIPT-END
