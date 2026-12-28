# Implementation receipt — PMAT-1082 — speed and correctness of the gates

verdict: PASS for the parts listed here; the ticket was closed on 2026-12-27, its other parts were done or closed as not planned.

## Identity

- ticket PMAT-1082 (forjar#1082), an umbrella ticket; kind: ci. Parts merged after v1.38.0: #2471, #2475, #2498, and the cargo-home rule.

## Parts

- #2471: five helper scripts have no bashrs errors left (gate B, arm 4b had counted 17).
- #2475: the Coverage job checks out the whole history. Two tests of gate T's alias map ask git for named commits and failed on every release tag from v1.35.1 to v1.38.0 for want of it.
- #2498: the Coverage job measures the whole workspace, as gate F does.
- `tests/falsification_hosted_jobs_do_not_cache_target/cargo_home.rs`: the rule of `scripts/lint-rust-cache-guard.sh` on parsed YAML, in a test that runs on every pull request. The script (1530 lines, awk) still runs; to remove it is the owner's decision.

## Falsifier

- Run 52125828919 of Coverage on `739fd926`, after #2475: the two tests pass, and the job is still red, line coverage 94.05 % against a floor of 95 %. All 14686 lines of `crates/forjar-contracts` count as missed, because without `--workspace` the tests of that crate do not run. Gate F, which has `--workspace`, measured 96.91 % on the tree of v1.38.0.
- A test compares the scope of the job with that of gate F and is red without `--workspace`.
- `the_cargo_home_rule_can_say_no`: 26 small workflows, of which 18 must be refused; most of the new ones came from the review of #2503. `rust-cache` in `mutation.yml` without the private cargo home is refused, too.

## Review

- #2471, #2475 and #2498: a REVIEW PASS for the merged head stands on each pull request.

## Not measured

- The first run on a release tag with all three parts comes with the next release.

IMPL-PMAT-1082-RECEIPT-END
