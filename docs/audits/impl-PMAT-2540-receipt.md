# Implementation receipt — PMAT-2540 — a failed store-import is an error

verdict: PASS with one fault open: a failed import does not always exit 1 (PMAT-2575).

## Identity

- ticket PMAT-2540 (forjar#2540); kind: code.
- #2544 (`9da787a1`): the change. #2557 (`c4696b6b`): the repair of two ratchets that #2544 turned red on main (test file length, untyped errors).
- This receipt was written after both merges, from the review of the merge commits. The author of the changes did not write it.

## Falsifier

Measured in the review, with stand-in providers and a program built from the commit before and after #2544:

- A provider that fails: exit 0 and "dry-run" before; exit 1 with provider and cause after, in text and with `--json` (`"status": "failed"`).
- The same import twice: the second one failed before; both exit 0 after. An entry with changed content is refused.
- A failed import followed by another one: before, the file left behind was stored in the next package; after, it is not.
- Faults planted one at a time in the new code turned tests red: no check of the folder's identity, links followed, write permission not given back, no removal, shared folder, old exit code, old JSON status, mismatch accepted, `meta.yaml` rewritten.
- #2557: the untyped ratchet is red at 777 (limit 776) without it and green with it; no test line was lost.

## Limits

- **The exit code is guessed from the text of the error, which holds the name of the package.** Measured with one and the same failure: `ripgrep` exits 1, `connection-pool` and `transport-core` 4, `partial-borrow` 2. PMAT-2575.
- Run as root without restriction, the faults "links followed" and "write permission not given back" stay green, because root can remove those folders anyway.
- With the temp folder and the store on different file systems every import fails. That is old, but it exits 1 now: PMAT-2572.
- A difference only in file modes, empty folders or dangling links is not seen, and two equal imports at once can make one fail: PMAT-2573.
- The check of the staging folder and its removal are two steps. A folder exchanged exactly in between would be removed.
- apt, nix, tofu, terraform and apr store nothing: forjar#2543.
- #2544 was merged while `file-health` and `examples-validate` were red on it.

## Not measured

- The whole library suite and clippy on the build host, `store sync --apply` (read only), imports from real providers.

IMPL-PMAT-2540-RECEIPT-END
