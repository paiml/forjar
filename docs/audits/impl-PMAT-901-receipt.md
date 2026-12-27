# Implementation receipt — PMAT-901 — lint, contracts and resource checks

verdict: PARTIAL — pepita is done; the contract that names a retired function follows in its own pull request.

## Identity

- ticket PMAT-901 (forjar#901); kind: code. Written on 2026-12-27, before the merge.

## What changed

- `src/resources/pepita/mod.rs`: `check_script` has one list for `present` and one for `absent`. Before, `absent` was checked with the list for `present`.

## Falsifier

- `falsify_901_*` in `src/resources/pepita/tests.rs` run the generated check in a shell. Before: 2 of 3 fail (`nothing is left`). After: 3 of 3 pass. The third holds that an `absent` which names no part is still not converged.
- The real program, a chroot directory made and then set to `absent`: before, `apply` removes it and exits 1, `check` exits 1, a second `apply` exits 1. After: 0, 0, 0.

## Not measured

- A real cgroup, overlay mount and network namespace. The tests cover their checks as text, and the overlay check on a mount that is there.

IMPL-PMAT-901-RECEIPT-END
