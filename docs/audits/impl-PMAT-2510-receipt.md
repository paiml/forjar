# Implementation receipt — PMAT-2510 — a pinned cargo package at another version does not pass check

verdict: COMPLETE

## Identity

- ticket PMAT-2510 (forjar#2510); kind: code. Written on 2026-12-27.

## What changed

- `src/resources/package_check.rs`: no digit may follow the pin, and no digit or dot may precede it.

## Measured

- v1.38.0, pin 1.2.3: live 1.2.30 and 11.2.3 pass.

## Falsifier

- `tests/falsification_group_03/cargo_pin.rs` runs the real check against a stand-in for cargo and the tool.

## Not covered

- A pre-release of the pinned version (1.2.3-rc1) still passes, as before. `apply` compares whole words when it installs.

IMPL-PMAT-2510-RECEIPT-END
