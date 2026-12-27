# Implementation receipt — PMAT-2489 — the store-import tests run no real import

verdict: PASS for the change as written; the reviews are on the pull request.

## Identity

- ticket PMAT-2489 (forjar#2489); kind: code.
- `src/cli/store_import.rs`: the step that runs the provider is passed in; the command passes the same one as before. `src/cli/tests_store_import.rs`: the tests pass a stand-in.

## Falsifier

- All test programs of `f41cead1` ran in a box without network in which `sudo`, `systemctl`, `apt-get`, `dpkg`, `docker`, `crontab`, `mount` and others are replaced by programs that write the call down and fail. Before: `apt-get install` three times and `docker create` twice, all from these tests; the same tests also started `cargo install`, `uv`, `nix`, `tofu`, `terraform` and `apr`.
- After: these tests make no call at all.
- The tests now fail if the wrong provider, reference or version is handed on. Before, they passed whatever the import answered.

## Not measured

- `execute_import` itself is no longer reached by a unit test. Before, it was reached, but no result was checked.
- The command answers OK for a failed import. That is unchanged, and one test says so; the decision is open on the ticket.

IMPL-PMAT-2489-RECEIPT-END
