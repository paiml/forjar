# Implementation receipt — PMAT-1557 — one apply --dry-run, with --format

verdict: COMPLETE

## Identity

- ticket PMAT-1557 (forjar#1557); kind: code. Written on 2026-12-27.

## What changed

- `src/cli/apply_format.rs`: `--format` sets the older flags, so both spellings run the same code.
- The help of the older flags says what they print. Measured on v1.38.0: the eight spellings of a dry run give four different outputs.

## Falsifier

- `tests/falsification_group_08/apply_format.rs` compares exit code, stdout and stderr of each format with each older flag, and holds that nothing is applied. A format that only looks is refused without `--dry-run`. `--format` beside any older flag that asks for something else is refused, each flag counted (from the review of #2506: seven combinations).

IMPL-PMAT-1557-RECEIPT-END
