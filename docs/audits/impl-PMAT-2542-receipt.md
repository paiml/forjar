# Implementation receipt — PMAT-2542 — a held apt package counts as installed

verdict: PASS. An older fault next to it is open: PMAT-2590.

## Identity

- ticket PMAT-2542 (forjar#2542); kind: code.
- #2567 (`830ef57e`): the check, the apply scripts and both imports take the dpkg states `ii` and `hi`.
- This receipt was written after the merge, from the review of the merge commit. The author of the change did not write it.

## Falsifier

- With the old pattern back in the package scripts and in the import, five tests are red. `a_held_package_at_another_version_fails_and_says_held` is green on the old code too.
- Each place was also put back alone, and each was caught.
- A held package with `state: absent`: before, exit 0 and no call of apt; after, `apt-get remove` is called and its exit 100 is passed on. In a simulation the real apt refuses the removal of a held package.

## Limits

- **The state query for drift does not ask for the state.** It prints the same for an installed package and for one that was removed with its settings left. By reading, `forjar drift` does not see that removal. This is older than #2567: PMAT-2590.
- An apply that asks for a held package to be absent fails now. That is right, and it can turn a green apply red.
- The script for `latest` is guarded by tests that compare its text; none runs it with a held package.

## Not measured

- The whole library suite and clippy, a full drift run, a real apply.

IMPL-PMAT-2542-RECEIPT-END
