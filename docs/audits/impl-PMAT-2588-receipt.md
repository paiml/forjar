# Implementation receipt — PMAT-2588 — building blocks of the saved list, and the records of four merged pull requests

verdict: PASS for the building blocks, which nothing calls; they have faults to repair before a command does (PMAT-2589).

## Identity

- ticket PMAT-2588 (forjar#2588), a part of forjar#2071, which stays open; kind: code.
- #2584 (`f3b9fe26`): the walk names what it could not read. #2585 (`d9db0bc5`): the list in one SQLite file. #2586 (`48d04851`): one build at a time, and an empty scan does not replace a list that has entries.
- The ticket was made after the three merges, because they named none and gate T cannot link them to a release. By order of the maintainer it was added to their texts afterwards.
- `.quorum/`: records for #2584, #2585, #2586 and #2567 (PMAT-2542), of a review made after the merge.
- The authors of the changes did not write this receipt.

## Falsifier

- 224 tests of the walker, the list, the package scripts and the import are green at `48d04851`.
- 33 faults were planted in the walker and the list, one at a time. 27 turned a test red. The other six are named in the evidence report of the round.
- Six threads with 25 builds each: never more than one at work. With the lock ignored, up to six.
- Three judges, who did not know of it, refuted all eight false claims that were mixed in, three of three each time.

## Limits

Each was shown in a run; all are in PMAT-2589.

- **A folder that is renamed or moved during the scan can be neither found nor named.** Renamed while its large parent was listed: 9 of 40 runs. The list is then short, says `not_read` 0 and replaces a full one. The texts of #2584 and #2586 say more than the code does.
- A file that another program writes at the path of the list during the scan is overwritten.
- Files of another program named `FILE.new-journal` and `FILE.new-wal` are deleted.

`forjar find` loses such folders too. By reading it did so before; it is no step back.

## Not measured

- macOS, NFS, a power loss, a disk that is really unmounted, the whole library suite and clippy.

IMPL-PMAT-2588-RECEIPT-END
