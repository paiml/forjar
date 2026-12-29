# Implementation receipt — PMAT-2521 — a check prints the same twice

verdict: PASS.

## Identity

- ticket PMAT-2521 (forjar#2521); kind: code. Written on 2026-12-28, before the merge.

## What changed

- The validators keep what they count and compare in sorted maps and sets instead of hash maps, and read the params in the order of their names.
- A dependency cycle is named in the order of the config.
- Findings, their words and the exit codes stay. The order is now the sorted one.

## Measured

`every_check_prints_the_same_twice` runs each `validate` check that takes no value six times on one config. On `732a9638` seven differ: `--exhaustive`, `--check-resource-limits`, `--check-owner-consistency`, `--check-group-consistency`, `--check-resource-unused-params`, `--check-resource-machine-balance` and `--check-resource-dependency-depth-variance`. With the change none does. A review lane found that the message about a cycle varied as well; `a_cycle_is_named_the_same_twice` covers it. Another found that `validate --strict` named another unknown param of `backup_remote_config` from run to run; they are now read in the order of their names, and `an_unknown_param_is_named_the_same_twice` covers it. Round four found the warnings about params that an include overwrites; `overwritten_params_are_named_in_order` covers them.

IMPL-PMAT-2521-RECEIPT-END
