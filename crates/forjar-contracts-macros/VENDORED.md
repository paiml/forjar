# Vendored Dependency

A copy of `aprender-contracts-macros` 0.31.2 from the crates.io registry cache
(paiml/aprender), the proc-macro crate behind `#[contract]`.

- **Upstream crate**: `aprender-contracts-macros` (crates.io library name: `provable_contracts_macros`)
- **Version**: 0.31.2
- **Package name here**: `forjar-contracts-macros`; `[lib] name` is unchanged so no `use` line in forjar moves.

## Deviations from the registry copy

- `src/lib.rs` carries one later upstream check, taken from 0.82.0:
  `registry_miss` with its helper and test. It takes the variable lookup as an
  argument, so the test sets no process-wide variable. When a build script sets
  `CONTRACT_BINDING_SOURCE=binding.yaml`, a `#[contract]` whose name it did not
  emit is a compile error. Without that variable nothing changes. The rest of
  `src/` is the 0.31.2 text.
- `tests/` and its `[[test]]` targets are not carried: they exercise the macro
  against upstream fixtures that are not in this repository. forjar's own
  `tests/contract_macros_are_not_inert.rs` covers the macro as forjar uses it.
- Package name and version are pinned by the workspace; nothing else in the
  manifest was edited.
