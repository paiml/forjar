# Implementation receipt — PMAT-2572 — store-import works when the temp folder and the store are on different file systems

verdict: PASS for the change as written; the reviews are on the pull request.

## Identity

- ticket PMAT-2572 (forjar#2572); kind: code. Found by the review of #2544 after its merge.
- `src/core/store/provider_exec.rs`: when the rename is refused because the store is on another file system, the import copies the staging folder beside the entry's place (`cp -a`) and renames the copy. A rename refused for another reason fails as before. When the folder of the entry cannot be made, the import fails as before, but the text now begins with `atomic move`.
- The sealing of a build (`sandbox_seal.rs`) still refuses to go from one file system to another. That is its documented rule (#410), and `atomic_move_to_store`, which it uses, is as before.

## Falsifier

- `a_move_between_file_systems_keeps_modes_and_links`: the entry appears with its modes and links, no half copy stays, the staging folder is gone, a file beside it keeps its content. Red without the change.
- `a_move_that_fails_half_way_leaves_no_entry_and_the_staging_folder`: the copy is removed, what was in the store stays, the staging folder stays.
- `a_refused_rename_on_one_file_system_is_not_a_copy`: a rename refused for another reason is an error as before, and it is tried once: no copy is made.
- An import with the store on another file system is imitated: the tests refuse the rename themselves, so they give the same answer on a machine with one file system.
- The built program with a stand-in `cargo`, the temp folder in memory and the store on disk: before, exit 1 and `Invalid cross-device link`; after, exit 0, and the entry has its program, its link and `meta.yaml`.

## Limits

- No real provider was run.
- A program that is stopped during the copy leaves a folder `content.part-*` in the entry, which has no `content` yet. The next import of the same package is not hindered by it, and nothing removes it but the removal of the entry.
- An import that fails at the move leaves the empty folder of the entry, as before this change; `store list --show-provider` shows it as `unknown`. To remove it could take it away from another import of the same package that runs at the same time.
- The copy needs the space twice for a moment and the program `cp`.

IMPL-PMAT-2572-RECEIPT-END
