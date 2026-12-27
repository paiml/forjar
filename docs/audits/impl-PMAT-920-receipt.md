# Implementation receipt — PMAT-920 — FJ-LOCK-001: per-machine, atomic, owner-checked state lock with bounded wait

verdict: PASS — the state lock is published atomically (C1), held from the pre-validate gates to the post-apply actions on both apply paths and not at all on a dry run (C2), and carries an owner id, a per-machine scope and a bounded FIFO wait (C3-C5); the lock falsifiers and the whole `cli::` suite are green at this head.

## Identity

- ticket PMAT-920 (forjar#920, master; children #921 C1, #922 C2, C3-C5 from #938); kind: code
- PR #930, branch `forjar-cop/fj-lock-001-c1c2`
- this receipt's own delta: `src/cli/commands/apply_lock_args.rs` (new), `src/cli/commands/apply_args.rs`, `src/cli/commands/mod.rs`, `src/cli/apply_lock_flags.rs`, `src/cli/apply.rs`, `src/cli/apply_from_plan.rs`, `src/cli/dispatch_apply_b.rs`, `src/cli/tests_fj_lock_c2.rs`, `src/cli/tests_fj_lock_c3_c5.rs`, test literals of `ApplyArgs`, `docs/roadmaps/roadmap.yaml` (row PMAT-920 added)

## Root cause (five whys, file-health red on this PR)

1. `file-health` was red on #930: `src/cli/apply.rs` 490 -> 501 lines and `src/cli/commands/apply_args.rs` 704 -> 711.
2. C2 spelled the dry-run-aware lock acquire out in `apply.rs`, and again in `apply_from_plan.rs`.
3. C3/C5 added `--lock-timeout` and widened `--force-unlock` inside `ApplyArgs`, a struct that already fills its file.
4. The ratchet refuses any growth of a file over 500 lines, so both additions needed a home of their own.
5. Neither had one: there was no shared lock helper and no args struct for the lock flags.

## Contract and falsifier

Contract: `apply_lock_flags::hold_apply_locks(config, state_dir, machine, force_unlock, dry_run)` returns `Ok(None)` and touches no lock file when `dry_run`; otherwise it holds the lock of every machine in `executor::lock_targets(config, machine)` until the guard drops. `apply` and `apply --plan-file` both take their lock through it. `--force-unlock [ID]` and `--lock-timeout <DUR>` parse exactly as before, from `ApplyLockArgs` flattened into `ApplyArgs`.

Falsifiers: `cli::tests_fj_lock_c2::falsify_fj_lock_c2_dry_run_takes_no_lock` (new) and `falsify_fj_lock_c2_lock_held_from_pre_validate_to_post_actions`; flag parsing by `cli::tests_fj_lock_c3_c5::c3_c5_flags_parse`; flag wiring by `cli::tests_flag_consumer_guard::every_declared_flag_is_consumed_or_refused`.

## file-health

`apply_args.rs` is back to 704 lines (equal to `main`), `apply.rs` is 499, `apply_from_plan.rs` 369 -> 367. No changed `.rs` file is both over 500 lines and longer than on `main`.

## Evidence (kfocus, `nice -n 19`, 2026-11-11)

RED, with `hold_apply_locks` made to return `Ok(None)` always (`cargo test --lib fj_lock_c2`):

    test cli::tests_fj_lock_c2::falsify_fj_lock_c2_dry_run_takes_no_lock ... FAILED
    test cli::tests_fj_lock_c2::falsify_fj_lock_c2_lock_held_from_pre_validate_to_post_actions ... FAILED
    test result: FAILED. 2 passed; 2 failed; 0 ignored; 0 measured; 13781 filtered out; finished in 0.31s

A first GREEN run was itself red on `every_declared_flag_is_consumed_or_refused`: the guard could not see the two flags being read through `args.lock`. `prepare_state_lock` now takes `&ApplyLockArgs`, which the guard follows; the guard is unchanged.

GREEN at this head:

    cargo test --lib fj_lock     test result: ok. 26 passed; 0 failed; 0 ignored
    cargo test --lib cli::       test result: ok. 8336 passed; 0 failed; 1 ignored
    cargo test --test falsification_plan_file_honours_every_flag --test falsification_yes_is_not_an_integrity_override --test falsification_state_integrity   17, 26 and 6 passed, 0 failed

`cargo fmt --all -- --check` rc=0; `cargo clippy --all-targets -- -D warnings` rc=0.

## Not measured here

The RED runs of the C1 and C3-C5 falsifiers were made by the authors of those commits and are not repeated in this receipt; here they are GREEN only. The issue's 8-parallel-apply falsifier is not implemented (lock span and release are tested instead).

- Three-lane review of PR #930 at a60316a (agy, Gemini 4 Carbon): 3/3 PASS; the refuted claims are listed under `quorum.refuted_claims` in the receipt. One lane finding (the FIFO claim in the `lock_wait.rs` module doc was wider than the code) is fixed in be9aa5db. Quorum receipt: `.quorum/forjar-cop-fj-lock-001-c1c2.json`, written by agy and committed unedited.

## Second part, for 1.39.0: `destroy` (2026-12-27)

`destroy` took no lock. Measured with the 1.38.0 build: `destroy` during an `apply` of the same machine removed the file, both exited 0, and `state.lock.yaml` still listed the file. `cmd_destroy` now holds the locks of its machines from before the first script to its last write.

Falsifier: `tests/falsification_group_13/falsification_920_destroy_takes_the_lock.rs`, three tests with real processes: `destroy` during `apply`, `apply` during `destroy`, and `destroy` after an `apply` that was killed with SIGKILL. Without the change to `src/cli/destroy.rs`: 0 passed, 3 failed. With it: 3 passed.

## Third part, for 1.39.0: a restore keeps the lock files (2026-12-27)

`undo`, `rollback --generation` and `snapshot restore` empty the state dir, and removed the lock of a running `apply` with it; a snapshot or a generation took a copy of a lock along. `clear_state_dir` leaves lock files where they are, and no copy of the state has one.

Falsifier: `falsify_920_a_restore_keeps_the_locks_and_no_copy_has_one` in `src/cli/tests_snapshot.rs`; red with `snapshot.rs` and `restore.rs` of main. That a restore also takes the locks comes with the next part.

## Fourth part, for 1.39.0: whole-state restores (2026-12-27)

`undo`, `rollback --generation` and `snapshot restore` hold the root lock and the lock of every machine there is (`state::hold_every_machine`), so none of them runs beside an `apply`.

Falsifiers, in the same test file: `a_restore_during_an_apply_is_refused_and_leaves_its_lock` and `apply_during_the_replay_of_an_undo_is_refused`. Without the change under `src/`: both fail. With it: 5 of 5 pass.

From the review of #2493:

- A restore held only the machines it could see, so an `apply` of a new machine could start beside it. Now `apply` and `destroy` take their machine locks and then look for the root lock, and the restore takes the root lock and then looks for machine locks. One of the two sees the other and steps back. `apply` of 1.38.0 looks at the root lock too.
- `snapshot restore` also holds the lock over the files shared by machines.
- `undo` refuses a state dir of several stacks before it takes a lock, and asks for the current generation again after it.
- `apply --rollback-on-failure` holds machine locks already, so it does not wait for the others.
- An encrypted machine (`state.lock.yaml.age`) is held too.

Falsifiers: `falsify_920_*` in `src/core/state/lock_scope/tests.rs` and `src/cli/tests_snapshot.rs`. With the four changes taken out, 4 of 5 fail; the fifth holds the order of locks that worked before. The order of the `undo` refusal has no test of its own.

From the second and third review of #2493:

- A restore can remove the folder of a machine just before an `apply` writes its lock there. The folder is made where the lock is written, and a folder that went away is a reason to try again, at most five times (`src/core/state/lock_folder.rs`). One such case was in `create_dir_all`: it says "File exists" when the folder goes away between its two looks.
- `undo` holds everything and holds everything again for the restore. Who holds the root lock takes no machine lock a second time, so an `apply` that is about to step back can not stop it.

Falsifiers: `falsify_920_restores_and_a_new_machine_do_not_break_each_other` runs 3000 restores beside applies of one and of two machines, and holds that no two have the state at once and that nobody is refused for another reason than a live holder; it passed 60 times in a row alone and 60 times with eight at once. `falsify_920_a_second_whole_hold_is_not_stopped_by_who_steps_back`. Without the retry, without the second look at the root lock, or with a second hold of the machine locks, one of them is red.

From the review of #2491, in the same file: refusals are checked for exit code 1 exactly; `a_destroy_refused_on_one_machine_gives_back_the_locks_of_the_others` runs `destroy` over two machines of which one is held; the `rm` stand-in finds the real `rm` through PATH. 6 of 6 pass.

## Fifth part, for 1.39.0: the commands that rewrite state (2026-12-27)

24 commands read a state file, change it and save it, and took no lock. `state_writer_lock::hold_for` now takes the locks for 23 of them where a command is dispatched; `apply --refresh-only` takes the ones of an `apply`.

Falsifier: `a_state_writer_during_an_apply_is_refused` runs all 24 beside a real `apply`, and four readers and previews that must not be refused. Without the change under `src/`: it fails. With it: 7 of 7 in the file pass.

From the review of #2494: `reseal --file` holds the state folder of that file, not the default one; `lock`, `lock-merge` and `lock-rebase` make the folder they write to first, so that they can hold it; a command on a folder that is not there makes none. Falsifier: `a_state_writer_holds_the_folder_it_writes_to`.

`apply --encrypt-state` encrypts the whole folder after its own locks are released; it now takes them all for that, and leaves the state as it is, with a warning, while another forjar works. Falsifier: `encrypt_state_leaves_the_state_of_a_running_apply_alone`.

## Sixth part, for 1.39.0: the stale lock (2026-12-27)

`reap_stale_if_unchanged` re-read the lock and then removed it, two steps. It now holds the kernel's lock (`File::lock`) on that very file for both, and `--force-unlock` goes the same way. A process that dies lets the kernel's lock go, and no extra file is left.

Falsifiers: `falsify_920_a_reaper_never_removes_the_lock_that_replaced_the_stale_one` puts a second forjar between the two steps. Before: `the live lock is gone`. After: it passes. `of_six_applies_on_a_stale_lock_one_runs` starts six real applies on one stale lock: one works, five are refused. It passed before the change, too: the window is short.

A forjar older than 1.39.0 on the same state does not take the kernel's lock.

From the review of #2495: every removal of a lock file (reaping, `--force-unlock`, release) now goes through `lock_remove::remove_if`. It holds the kernel's lock on the open file and checks by device and inode that the path still leads to it. `--force-unlock <ID>` says so when another lock took the place. Falsifiers in `process_lock/tests.rs`: `falsify_920_a_lock_with_the_same_content_is_another_lock` and `falsify_920_a_release_waits_for_who_removes_the_lock`. On a filesystem without kernel locks a release falls back to a plain look; reaping is refused there.

IMPL-PMAT-920-RECEIPT-END
