IMPL-PMAT-2624-RECEIPT-START

## Identity

- ticket PMAT-2624 (forjar#2624); kind: docs. Written on 2027-01-01.

## Falsifier

- Gate H (`scripts/dogfood/crux-reconcile.sh`): 8 of 8 behaviours of the `[1.41.0]` changelog have a reconciled row in `docs/audits/crux-1.41.0.md`, each naming >= 3 of the 28 surveyed systems.
- Lockfile parity (`cargo metadata --locked --format-version 1`): `Cargo.toml`, `crates/forjar-local/Cargo.toml`, and `Cargo.lock` agree on `1.41.0`.

## What it found

- All eight `[1.41.0]` behaviour bullets reconcile cleanly against the 28-system roster and cite existing test/source evidence in `e6d3f560`.

IMPL-PMAT-2624-RECEIPT-END
