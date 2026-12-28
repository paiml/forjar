# Implementation receipt — PMAT-2575 — a failed store-import exits 1 whatever its error says

verdict: PASS for the change as written; the reviews are on the pull request.

## Identity

- ticket PMAT-2575 (forjar#2575); kind: code. Found by the review of #2544 after its merge.
- `src/cli/store_import.rs`: the command declares the class of its error; before, the exit code was guessed from the text. `src/cli/dispatch.rs`: `store-import` goes the way of the other commands with a declared class.

## Falsifier

- `a_failed_import_exits_1_whatever_its_error_says`: four package names, four causes, exit code 1 each time.
- `a_refused_import_has_a_fixed_exit_code`: a bad reference exits 3 as before. An unknown provider exits 1 whatever its name; before, `transport` exited 4 and `partial` 2.
- `the_program_exits_with_the_declared_class`: the same through the dispatcher that the program uses.
- The built program with a stand-in `cargo` that always fails in the same way, before and after:

| Package | Before | After |
|---|---|---|
| ripgrep | 1 | 1 |
| connection-pool | 4 | 1 |
| transport-core | 4 | 1 |
| partial-borrow | 2 | 1 |

## Limits

- Other commands whose errors hold a name can have the same fault: every error without a declared class is still guessed from its text (`legacy_prose_class`, forjar#417).
- `forjar::cli::dispatch`, the way that returns plain text, still loses the class; the program does not use it for this command.

IMPL-PMAT-2575-RECEIPT-END
