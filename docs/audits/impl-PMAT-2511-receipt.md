# Implementation receipt — PMAT-2511 — the tree hash does not know the time

verdict: PASS.

## Identity

- ticket PMAT-2511 (forjar#2511); kind: code. Written on 2026-12-28, before the merge.

## What changed

- `chunk_directory` packs files without their time, owner and holes. The mode is 755 for a program and 644 for the rest, so a setuid bit is not packed.
- The `tree_hash` of a new archive differs from the one an older forjar gave. Nothing in the code compares two of them: `store_archive.rs` prints the field and refuses it when it is empty. Archives that exist stay readable.

## Measured

- `the_tree_hash_does_not_know_the_time` and `the_tree_hash_does_not_know_the_holes` fail without the change and pass with it. The holes were found by a review lane.
- 1257 tests of `core::store` pass.
- `test_fj1349_store_hash_deterministic` failed for this reason in the CI of #2534.

IMPL-PMAT-2511-RECEIPT-END
