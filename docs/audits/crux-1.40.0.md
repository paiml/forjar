# CRUX Audit — forjar 1.40.0

## Method

**When, and from what.** Written on 2026-12-30 against the `[1.40.0]` section of
`CHANGELOG.md`. Gate H (`scripts/dogfood/crux-reconcile.sh`) reads 6 behaviour
paragraphs in that section; each has one row below.

**Who wrote it.** Prepared from the v1.40.0 changelog and test suite; reviews
are recorded on the pull request.

**What was measured, and what was not.**

- `verified by tests` cites unit and end-to-end tests in this tree at
  `0b549eec` (main with all pull requests of 1.40.0).
- Every comparator is `not_measured`: the text is from each project's public
  documentation; no comparator was installed or run, and no version is claimed.

This file records that a comparison was written for each behaviour. It is not
evidence that forjar matches or beats any system named here.

## Reconciliation

| Behaviour | Systems | What the comparison found |
|---|---|---|
| forjar store-import fails when the import failed (PMAT-2540, #2540) | Nix, Guix, Bazel | forjar: `verified by tests`, failed imports now exit 1 regardless of error message and report `failed` in `--json` instead of `dry-run` / exit 0. Evidence: `src/cli/store_import.rs`, `src/cli/tests_store_import.rs`, `src/core/store/provider_exec.rs`, `src/core/store/tests_provider_exec.rs`. Comparators (`not_measured`): `nix store add` / `nix-prefetch-url`, `guix download`, and `bazel fetch` all exit non-zero on fetch or import failure and never report a silent dry-run pass. Difference that stays: five providers (apt, nix, tofu, terraform, apr) still produce empty staging directories and therefore fail loudly (#2543). |
| forjar verb serve refuses requests with a foreign Host or Origin header with 403 | Kubernetes, Vault, Docker | forjar: `verified by tests`, `forjar verb serve` rejects foreign `Host` or `Origin` headers with HTTP 403 across routes while allowing the bound host/IP and `localhost` on loopback. Evidence: `src/verb/http_guard.rs`, `src/verb/http.rs`, `src/core/webhook_http.rs`, `tests/e2e_verb_http_t.rs`. Comparators (`not_measured`): Kubernetes API server enforces TLS client/bearer auth and CORS origin allowlists; Vault enforces token auth and explicit CORS `allowed_origins`; Docker Engine daemon binds a local Unix socket by default and requires TLS for TCP. Difference that stays: `verb serve` is still plain HTTP over loopback with Host/Origin guarding rather than mTLS. |
| forjar find looks twice at a folder renamed while it runs (#2071) | Nix, Bazel, Ansible | forjar: `verified by tests`, `find_walker::walk_all` retries directories that vanish or move mid-scan and records unreadable or relocated entries explicitly. Evidence: `src/core/find_walker.rs`, `src/core/find_walker_lost_tests.rs`. Comparators (`not_measured`): Nix evaluates immutable store paths and snapshots source trees before evaluation; Bazel hashes declared inputs and fails on missing paths; Ansible `find` module reports inaccessible paths as warnings or failures depending on flags. Difference that stays: live working trees can still change after the second pass completes. |
| Importing the same thing twice works (PMAT-2540, #2540) | Nix, Guix, OSTree | forjar: `verified by tests`, re-importing identical content into an existing store address succeeds idempotently while mismatched content at the same address is refused. Evidence: `src/core/store/provider_exec.rs`, `src/core/store/tests_provider_exec.rs`. Comparators (`not_measured`): Nix content-addressed store paths, Guix store deduplication, and OSTree object commits all treat identical content at an existing address as a no-op success and reject corrupted/mismatched objects. Difference that stays: store entries are directory trees rather than immutable read-only bind mounts. |
| Every import has a staging folder of its own (PMAT-2540, #2540) | Nix, OSTree, Podman | forjar: `verified by tests`, each `store-import` creates an isolated temporary staging directory so failed or concurrent imports cannot leak files into another import. Evidence: `src/core/store/provider_exec.rs`, `src/core/store/tests_provider_exec.rs`. Comparators (`not_measured`): Nix builds each derivation in its own isolated temp directory, OSTree stages commits in per-transaction staging directories before atomic rename, and Podman/Buildah stage image layers in unique temp directories. Difference that stays: cross-filesystem temp-to-store moves are tracked separately in #2572. |
| A package on hold counts as installed (PMAT-2542, #2542) | Ansible, Puppet, Chef | forjar: `verified by tests`, apt `package` checks recognize `dpkg -l` state `hi` (held installed) alongside `ii`, and `state: absent` fails honestly when apt refuses to remove a held package. Evidence: `src/resources/package/mod.rs`, `src/resources/package_check.rs`, `src/cli/import_cmd.rs`, `src/cli/state_import_brownfield.rs`. Comparators (`not_measured`): Ansible `apt`, Puppet `package` (apt provider), and Chef `apt_package` all treat held packages as installed and require explicit unhold/allow-change-held-packages to remove or upgrade them. Difference that stays: drift detection for `rc` (removed with config files left) is tracked in #2590. |
