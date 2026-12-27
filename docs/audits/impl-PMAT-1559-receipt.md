# Implementation receipt — PMAT-1559 — forjar surface --format json

verdict: COMPLETE

## Identity

- ticket PMAT-1559 (forjar#1559); kind: code. Written on 2026-12-27.

## What changed

- `src/cli/surface.rs`: prints `verb::partition`, which its own tests hold equal to the live clap tree in both directions.

## Falsifier

- `cli::surface::tests`: both formats list every command once; a command that is not on all transports says why.
- `verb::partition::tests::the_partition_is_total` fails when a command has no row.

IMPL-PMAT-1559-RECEIPT-END
