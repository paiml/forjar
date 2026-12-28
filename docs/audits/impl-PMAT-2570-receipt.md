# Implementation receipt — PMAT-2570 — every flag ends on a ring

verdict: PASS.

## Identity

- ticket PMAT-2570 (forjar#2570); kind: code. Written on 2026-12-28, before the merge.

## What changed

- Nine flags of `graph` and one of `validate` walk the longest chain of dependencies. On a ring that walk has no end. They ask `build_execution_order` first now, which names the ring; the exit code is 1.
- Six of the ten read the file without a check. A dependency on a resource that is not there is refused by them as well now; before, it was left out of the walk.

## Measured

`every_flag_ends_on_a_ring` runs every flag of `graph` and `validate` that takes no value on a ring of three, ten seconds for each. On `c4696b6b` the ten do not end by themselves; with the change all do. `the_ring_is_named` checks the text and the exit code. A flag that takes a value is not run.

IMPL-PMAT-2570-RECEIPT-END
