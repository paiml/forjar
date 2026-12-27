# Implementation receipt — PMAT-1560 — every command declares its intent; host is the default noun

verdict: COMPLETE

## Identity

- ticket PMAT-1560 (forjar#1560); kind: code. Written on 2026-12-27.

## What changed

- `src/verb/intent.rs`: one intent for each command: read, write, act or serve.
- `src/main.rs`: a leading `host` is taken out before the arguments are read, and before an error about secrets is redacted.

## Falsifier

- `every_command_has_exactly_one_intent_and_no_row_is_stale` compares the table with the partition, which is held equal to the live commands.
- `tests/falsification_group_09/surface_intents.rs` runs every command declared `read` and compares the files before and after. Moving `fmt` to `read` turns it red.
- From the review of #2505: `a_read_command_runs_no_command_of_the_config` applies a config with a data source, an ambient input, an output comparison and a `sops` provider that each leave a mark, and then runs every `read` command. It found `plan`, `plan-compact`, `compliance`, `explain`, `prove` and `show`; they are `act` now. `agent` and `watch` are both `act`: they can apply, and `act` is stronger than `serve`.

## Not measured

- That a `write` command acts on no machine. The intents of `write`, `act` and `serve` were read from the source.
- 21 of the 108 `read` commands do not reach success in that test: most stop at a missing argument.

IMPL-PMAT-1560-RECEIPT-END
