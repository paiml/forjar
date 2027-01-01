# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.41.0] - 2027-01-01

Minor release after v1.40.0. Adds explicit per-verb `Access` policies through
unified `verb::dispatch` (#2608), adds the `forjar shell-growth` command to
measure bash growth across git history (#2610–#2613), populates `$STAGING` for
the five remaining `store-import` providers (#2618), hardens `store-import`
hashing and cross-filesystem moves (#2614, #2616), improves `apt` drift queries
(#2615), tightens `apply` look-only flag validation (#2617), and repairs
state-lock, generation-restore, and `find` concurrency faults (#2619, #2620,
#2622). Also links `AGENTS.md` to `CLAUDE.md` (#2531) and bumps
`forjar-arbiter-web` dependencies to `aprender-present-lib`/`aprender-test-lib`
`0.83.2` (#2623).

### Added

**Every verb declares an explicit Access policy and routes through `verb::dispatch` (PMAT-2607, #2608).**
Each verb now states who may run it, and one check asks for it before the verb
runs, whether the call came from the command line, MCP or HTTP. Over HTTP nobody
is proven yet: `forjar verb serve` still answers whoever reaches its port, as
before. For wrong input, the MCP error text now names the verb and says invalid
params; its code on the wire is still `-32603`.

**`forjar shell-growth` measures bash file growth across git commits (#2610, #2611, #2612, #2613).**
Reads git tree blobs through a single git process, classifies bash files,
refuses symlinks, and reports net bash growth against the `shell-growth-v1`
contract.

### Fixed

**`forjar store-import` supports cross-filesystem moves, hashes modes/symlinks/empty directories, and handles concurrent equal imports (#2614, #2616).**
Cross-filesystem staging-to-store moves use zero-unsafe FD-relative traversal,
store hashing includes file modes, empty directories, and symlinks, and
concurrent identical imports resolve idempotently.

**`forjar store-import` populates `$STAGING` for apt, nix, tofu, terraform, and apr providers (#2618).**
Closes the empty-staging gap noted in v1.40.0 (#2543) so all five providers
stage their fetched artefacts into `$STAGING` before store import.

**apt package drift queries recognize `rc`-removed packages (#2615).**
`dpkg -l` state `rc` (removed with residual config) is now distinguished in
drift state queries instead of being misclassified.

**`forjar apply` accepts matching look-only flags with `--format` and rejects `--diff-only`/`--output-scripts` conflicts (#2617).**
Compatible look-only flag combinations with `--format` succeed while conflicting
`--diff-only` and `--output-scripts` options are rejected loudly.

**State lock removal and generation restore re-check sources under locks and preserve generations (#2619, #2622).**
Follow-up lock-removal safeguards (#2494, #2495) and locked re-checks on restore
sources prevent stale-source overwrites and preserve existing generations during
snapshot/undo replay.

**`forjar find` repairs concurrent-walk, staging, and safety faults in `find_store` and `find_walker` (#2620).**
Hardens directory-stamp tracking and staging isolation when trees change
concurrently during `find` walks.

## [1.40.0] - 2026-12-30

Minor release after v1.39.0. Hardens `forjar verb serve` against foreign `Host`
and `Origin` headers (403), makes `forjar store-import` fail loudly with
isolated staging directories and idempotent re-imports, improves `forjar find`
rename handling, treats held apt packages as installed, and splits long
functions to meet the Grade A complexity gate (#2526, #2602, #2603). **One
change can break a script that worked:** `forjar store-import` now exits 1
instead of 0 on a failed import (including five providers whose staging
directory is currently empty, tracked in #2543).

### Changed

**`forjar store-import` fails when the import failed (PMAT-2540, #2540).** It
printed "dry-run — transport unavailable" and exited 0, so a script could not
see that nothing was imported. It now exits 1, whatever the package is called
(PMAT-2575, #2575), and names the provider and the cause. With `--json` the status is `failed`, where it was `dry-run`. **This can
break a script** that relied on the exit code 0. An import that worked prints
and exits as before.
**This shows that five providers never stored anything:** apt, nix, tofu,
terraform and apr put nothing into the store, whatever their command did, and
their import now fails with "staging directory is empty" (#2543).

### Fixed

**`forjar verb serve` refuses requests with a foreign `Host` or `Origin` header with 403.** On every route, `Host` must name the dialled canonical socket IP, `localhost` (on loopback connections), or the `--bind` value when it is a hostname, alone or with the served port. An `Origin`, if sent, must use `http://`, match the `Host` header's host, and carry the served port (port omission is allowed only when serving on port 80).

**`forjar find` looks twice at a folder renamed while it runs (#2071).** If the
folder is back at the end, its content is in the answer. The library function
`find_walker::walk_all` also names what it could not read or what moved under it.

**Importing the same thing twice works (PMAT-2540, #2540).** The second import
failed because its place in the store was taken. An entry with the same content
is now left as it is and the import succeeds. One whose content no longer
matches its address is refused. The re-imports of `store sync --apply` follow
the same rule.

**Every import has a staging folder of its own (PMAT-2540, #2540).** All
`store-import` runs shared one. What a failed import left there, or a second one
wrote at the same time, could end up in the store as part of another package.

**A package on hold counts as installed (PMAT-2542, #2542).** `apt-mark hold`
changes the state in `dpkg -l` from `ii` to `hi`, and the apt `package` resource
knew only `ii`. A held package in the right version was reported as missing for
ever, and one with `state: absent` was reported as gone while it was still
there. The second now fails, because apt refuses to remove a held package.
`forjar import` lists held packages too.

## [1.39.0] - 2026-12-28

Minor release after v1.38.0. A command that changes state is now refused while another forjar works on the same state, where it used to run and could lose what the other had recorded. **Three things can break a script or a config that worked:** such a refusal exits 1; `apply --output` with a word other than `events` is refused; and a cargo package that is not at its pinned version now fails `forjar check`. A forjar older than 1.39.0 on the same state folder does not take part in the new check of a stale lock, so upgrade all machines that share one.

### Added

**`forjar image comply` asks every pinned program for its version (PMAT-1556, #1556).**
It runs each `github_release` and cargo binary that the config pins with
`--version` and fails when the answer is not the pin. A pin that can not be
asked that way, or a config without a pin, has no verdict (exit 2). `forjar image`
works as before.

**`forjar disk comply` judges the disk of the computer it runs on (PMAT-1556, #1556).**
Free space over the floor of each `disk_budget`, `TMPDIR` set, and a `ttl_tree`
rule for every scratch directory. Without a `disk_budget` there is no verdict. It
changes nothing and has the exit codes of `forjar comply`.

**`forjar comply` judges a config by every `validate --check-*` rule in one pass (PMAT-1555, #1555).**
It exits 0 for a pass, 1 for findings, 2 when there is no verdict and 3 when a
rule broke its contract. Most `--check-*` flags exit 0 even when they print
findings: on a bad config on which 39 of them find something, 8 exit 1, and
with `--json` 3. Their exit codes do not change here; `comply` reads what they
found instead. Flags that need a value are judged with `--rule NAME=VALUE`.

**`forjar surface` lists every command and where it can be reached (PMAT-1559, #1559).**
`--format json` prints one document with the version and, for each command, its
transports, its status and the reason or ticket when it is not on all of them.

**Every command declares its intent, and `host` is the default noun (PMAT-1560, #1560).**
`forjar surface` shows for each command whether it can `read`, `write` files on
this computer, `act` on machines, or `serve`. `forjar host apply` is the same as
`forjar apply`. No command changes what it does.

**One `apply --dry-run`, with `--format` for what it prints (PMAT-1557, #1557).**
`text`, `json`, `graph`, `cost` and `check` are all the outputs there are. The
`--dry-run-*` flags and `--check` stay and mean the same as before. Their help
now says what they do: `--dry-run-diff`, `--dry-run-summary` and
`--dry-run-shell` print what `--dry-run` prints, `--dry-run-verbose` what
`--dry-run-graph` prints. `--format graph`, `cost` and `check` without
`--dry-run` are refused, and nothing is applied.

### Changed

**`apply --output` takes only `events`, and `--format events` replaces it (PMAT-1558, #1558).**
Everywhere else `--output` names a file. In `apply` any other word was ignored
and the apply ran: `apply --output plan.json` wrote no file and changed the
machine. It is refused now, before anything runs, so a script that passes such a
word has to drop it. `--output events` stays.

### Fixed

**`forjar destroy` is refused while another forjar works on the machine (#920).** It now takes the state lock of each machine it works on, the one `forjar apply` takes. While another forjar holds that lock, `destroy` is refused before it removes anything, names the owner and exits 1; an `apply` during a `destroy` is refused the same way. Before, a `destroy` during an `apply` removed the resources, both exited 0, and the state still listed them. A lock left by a process that died is cleared.

**`undo`, `rollback --generation` and `snapshot restore` are refused while another forjar works on the state (#920).** They replace the state of every machine, so they now take the lock of every machine, also of those outside `-m`. Before, they ran beside an `apply` and deleted its lock, so a third forjar could start as well. Generations and snapshots no longer hold a copy of a lock file, and a copy in an old one is not restored. `apply --rollback-on-failure` meets the same rule: while another machine is worked on, it prints a warning and does not roll back.

**A command that rewrites state is refused while another forjar works on it (#920).** This covers `lock`, `lock-prune`, `lock-gc`, `lock-compact`, `lock-compact-all`, `lock-sign`, `lock-rotate-keys`, `lock-defrag`, `lock-normalize`, `lock-repair`, `lock-rehash`, `lock-restore`, `lock-tag`, `lock-migrate`, `lock-merge` and `lock-rebase` into a state folder, `reseal`, `state-mv`, `state-rm`, `state-encrypt`, `state-decrypt`, `state-rekey` and `apply --refresh-only`. Before, such a command could save an older copy over what a running `apply` had recorded. Previews and commands that only read are not refused. `apply --encrypt-state` encrypts the state of every machine at the end: while another forjar works, it leaves the state unencrypted, prints a warning and still exits 0.

**A forjar that clears a stale lock can no longer remove a live one (#920).** It read the lock, found its owner dead and then removed the file. When a second forjar cleared the lock and took it in between, the first removed that new lock, and a third could start. The check and the removal are now one step, also for `--force-unlock`.

**An unsafe notify command no longer stops self-repair (#2488).** Since 1.38.0 `drift --auto-remediate` and `agent --auto-apply` repaired nothing when `policy.notify` held a command that fails the shell check. Now they repair, do not run that command and print a warning that names it. The exit codes are those of 1.37.0. An unsafe `policy.pre_apply` or `policy.post_apply` still refuses the whole repair, and `forjar apply`, `watch --apply`, `validate` and `lint` still refuse every unsafe command.

**A pinned cargo package at another version no longer passes (PMAT-2510, #2510).**
`forjar check` looked for the pin anywhere in what `--version` prints, so a live
1.2.30 or 11.2.3 passed for `version: "1.2.3"`. It fails now, and `apply`
installs the pinned version.

**A `pepita` resource with `state: absent` can converge (#901).** This holds for a resource that names what to remove; one that names no part still fails, because nothing can be shown. `apply` removed the isolation and then checked that it was still there, so it exited 1 every time, and `check` failed as well. Now the check asks that the cgroup, the chroot directory, the overlay mount and the network namespace are gone. If one is left, it still fails.

## [1.38.0] - 2026-12-27

Minor release after v1.37.0. `forjar apply` now refuses an unsafe command under `policy:`, so a config that applied before can be refused now. **A machine that repairs itself stops doing so** when its config holds such a command, until the command is changed: `drift --auto-remediate` and `agent --auto-apply` repair by way of `apply`. Run `forjar validate` of this version on your configs before you upgrade.

### Changed

**`forjar apply` refuses an unsafe command under `policy:` (#2472).** Before, those hooks ran without the shell check that scripts and resource hooks get: `curl ... | sh` in `policy.pre_apply` ran and `apply` exited 0. Now `apply` exits with code 3 before it changes a resource, also with `--dry-run`. If the check for drift before the apply found some, the state lock already says `drifted`. This covers `pre_apply`, `post_apply` and the `notify` commands `on_success`, `on_failure` and `on_drift`. `drift --auto-remediate` and `agent --auto-apply` meet the same refusal: they repair nothing and exit with code 3. With 1.37.0 they repaired.

**`forjar validate` and `forjar lint` report unsafe hooks too (#2472).** They now read the hooks under `policy:`, the `pre_apply` and `post_apply` hooks of a resource and the `checks:` blocks, and exit with code 3 when `apply` would refuse one. The `validate` and `lint` verbs report it too, also over MCP (`valid: false`, `gate_passed: false`), but `forjar verb call` still exits 0. `forjar validate` with `--exhaustive`, `--deep`, `--strict-deps`, `--dry-expand`, `--policy-file` or a `--check-...` option still does not make this check. Commands under `data:` and the health checks of a rollout or promotion still run unchecked.

**`forjar lint --sarif` exits with code 3 when `forjar apply` would refuse the config (#2472).** Before, it exited 0. It still prints the report.

**`forjar drift` does not run an unsafe `on_drift` command (#2472).** Without `--auto-remediate` it prints a warning and the exit code stays the same, so an alert that such a command used to send is no longer sent. With `--auto-remediate` the repair is refused first: nothing is repaired, the warning is not printed and the exit code is 3. `forjar validate` finds the command.

### Added

**`disk_budget` can remove named git clones (#2330).** `budget_remove_dirs` lists them by absolute path. Each must lie below the `path` of the budget, and the checks need root, so set `sudo: true` unless forjar runs as root. `forjar apply` removes each one whatever the watermark. While the entry is still in the config it removes a clone that came back, unless `policy.tripwire` is `false`: then `apply` does not look. `forjar plan` names the clones when it plans the resource, but not when only a clone came back. The timer of the budget, `drift --auto-remediate`, `agent --auto-apply` and `watch --apply` never remove one. `forjar apply` from cron, a systemd timer or a first-boot unit, and `forjar trigger`, count as started by hand and do remove it. `apply` keeps a clone, finishes the rest and then fails with the reason when the clone has:

- uncommitted work, a stash, an autostash, or a rebase, merge or other git operation that is not finished
- a commit that is on no remote branch, also when only a tag, a note or the reflog holds it
- a linked worktree, a submodule or another clone inside it
- a mount on it or inside it, or a container that has it mounted
- a process that uses it
- a check that could not run, or a process that root cannot look at, as in a container without that right

An amended or rebased commit stays in the reflog and keeps the clone; the message names the command that clears it. All that is only in the clone goes with it: files that git ignores, local tags and branch names, `.git/config` and hooks. "Pushed" means what the clone last saw of its remote. A folder that is not a clone of its own is always kept. Remove the entry from the config when it is done. If the clone comes back, `drift --auto-remediate` and `agent --auto-apply` keep it, and when they repair a drift the budget counts as failed: what depends on it is skipped, the other resources are still repaired, and `agent --pull --auto-apply` ends.

Not seen by these checks: a write after the git checks, a mount or a process that starts after the last look at them, a clone that is a layer of an overlay mount, a clone made from this one with `--shared` or `--reference` (it breaks), an old graft file, git-lfs or git-annex content that was never uploaded, and a process in a PID namespace that is not visible to root there.

`forjar-contracts` 0.31.4 and `forjar-contracts-macros` 0.31.3 are unchanged. CI, release workflow and test changes are not listed.

## [1.37.0] - 2026-12-27

Minor release after v1.36.0. `forjar validate` and `forjar lint` now fail when `forjar apply` would refuse a script that forjar generates for a resource, so a config that passed them before can fail now.

### Added

**The library can generate an apply script for one mode, create or update.** `forjar::core::codegen` has two new functions, `apply_script_mode` and `apply_scripts_for_read`, and the types `ApplyMode`, `ReadMask` and `ReadScript`. They prepare for `iam_role` (#2180). No resource type has a separate create or update script yet, and every `iam_role` config is still refused. `ExecOutput::printed_line` tells whether a command printed a given line (#2466).

### Changed

**`forjar validate` and `forjar lint` fail on a generated script that `forjar apply` would refuse (#2457).** Before, `validate` said OK and `lint` gave a warning, and the apply then failed. Both now exit with code 3 and name the resource and the rule, for example SEC008 for `curl ... | sh`. To fix that one, download to a file and then run it.

- The check reads every resource, also one whose `when` is false on its machine and which `apply` would skip.
- The word `eval` as an argument of another program, as in `tool eval --model x`, is reported as SEC001. `apply` already refused it.
- The check does not read the `pre_apply` and `post_apply` hooks of a resource yet. `apply` still refuses a bad one: a `pre_apply` hook before the resource is changed, a `post_apply` hook only after.
- `forjar lint --sarif`, `forjar verb call validate`, and `forjar validate` with `--exhaustive`, `--deep`, `--policy-file` or a `--check-...` option do not make this check yet.
- `forjar lint --json` has two new keys, `errors` and `i8_errors`.

**In the `forjar` library, `DriftArgs.file` is now `Option<PathBuf>` (#2459).** It was `PathBuf`. Code that builds or reads `forjar::cli::commands::DriftArgs` no longer compiles until it handles `None`, which means that no `-f` was given.

### Fixed

**`forjar drift -f FILE` fails when FILE does not exist (#2459).** Before, it left out the config without a word, compared the machine with the saved state alone and could exit 0. Without `-f`, `drift` still reads `./forjar.yaml` if it is there and uses the saved state alone if it is not.

**A service that is not declared `running` is no longer started by `restart_on` (#2458).** `systemctl reload-or-restart` starts a unit that is stopped. A service with `state: stopped`, `disabled` or `enabled` and a `restart_on` list got that command at the end of its apply script. Now only `state: running` does. A service declared `enabled` or `disabled` that is running is therefore no longer reloaded when its `restart_on` resources change.

**`forjar plan --machine NAME --out FILE` writes only that machine's resources in `execution_order` (#2456).** Before, the list in the plan file also named resources of the other machines. The changes in the file were already limited to the machine. The list of resources that were not probed, `unprobed`, is now limited in the same way.

`forjar-contracts` 0.31.4 and `forjar-contracts-macros` 0.31.3 are unchanged. CI, release workflow and test changes are not listed.

## [1.36.0] - 2026-12-26

Minor release after v1.35.1. It adds three subcommands, `find`, `observe` and `permission-deny`, and `forjar check` now fails on a `disk_budget` that is not met.

### Added

**`forjar find TERM...` scans one filesystem live for entries that match every term (#2071).** A term is `kind:file`, `kind:dir`, `kind:symlink`, `kind:store`, `name:TEXT` or a bare word; `name:` and bare words match part of a file name in any letter case, and terms are split at white space even inside quotes. `--root DIR` picks the folder (default: the current one). Each match is printed as soon as it is found, as its kind and path, or with `--json` as one object per line with `path`, `path_lossy`, `kind`, `mtime` and `uid`. Control characters and marks that reorder text are escaped in text output. Stores such as `node_modules` or `target` are reported as `store` and not entered. Secret paths are left out, a secret root is refused, and folders below the root that cannot be read are skipped without a message. On Linux a mount that shows only part of a filesystem, such as a bind mount, is skipped unless `--root` names it or a folder below it. An empty or unknown term is an error and exits 1.

**`forjar observe` reads this machine once and prints one JSON line per value.** The values are load over 1 and 5 minutes, task count, available and total memory, used swap, uptime, boot id and CPU count. A value that cannot be read is `not_measured`, never zero; the reason goes to stderr and the command still exits 0. Away from Linux the values read from `/proc` are `not_applicable`. `--host NAME` sets the recorded host name, and is required where `/proc/sys/kernel/hostname` cannot be read.

**`forjar permission-deny` refuses a Claude Code permission request for the Bash tool (#2387).** It reads the `PermissionRequest` event on stdin, for sessions where nobody is there to answer. It can refuse or say nothing, never approve: an event that names another tool or hook event gets no output, and an event that cannot be read, or is over 4 MiB, is refused. `--log FILE` appends one JSON line per refusal to a file with mode 0600, with at most the first word of the command and never its arguments; `--label NAME` sets the session name in that line. A log that cannot be written is reported on stderr and does not change the answer.

**`disk_budget` can also watch and free inodes (#2429, #2430).** A budget can now set an inode limit, `budget_inode_high_watermark_pct` (1 to 99). At or above that share of used inodes `forjar check` fails, and it also fails, as `unmeasured`, when the filesystem gives no inode figure. A `forjar apply` that applies the budget fails in the same cases, and `forjar drift` skips a resource whose apply failed; for one whose apply passed, `forjar drift` reports the change of tier. The pass reports the tier `pressure`, or `unmeasured` without a figure; too few free bytes stay `critical`, and bytes at or above the high watermark stay `pressure`. Both inode settings are off by default: a budget without `budget_inode_high_watermark_pct` does not read inodes. The other `disk_budget` changes in this release apply to every budget.

With `budget_inode_target_used_pct` (at least 1 and below the inode limit, which it needs) the pass also acts on inodes: it starts when they reach the limit and deletes until the target is met. A pass that is also over its byte limit still deletes nothing when the byte target cannot be reached. Before it deletes for inodes, it counts what deleting all eligible candidates on the filesystem of the budget would free: each inode once, also when a bind mount shows a folder twice, and a hard-linked file only when all its links are inside them. A single file that is bind-mounted onto another candidate is still counted twice. If that cannot reach the target, or cannot be measured, a pass for inodes alone deletes nothing, a pass for bytes and inodes goes on for bytes only; the log says `UNREACHABLE` with the shortfall or `inode reach NOT MEASURED` with the reason. Unless it is a preview, such a pass fails, and its FAILED line gives that result, even when something else was not measured first. Once no more bytes are needed, the pass keeps candidates on other filesystems. A pass that is not a preview also fails when it reclaimed for inodes and they are still above the target, or when their figure cannot be read; without the figure it still reclaims for bytes.

### Changed

**`disk_budget`: `forjar check` fails when the budget is not met (#2393).** Before, it passed every budget: one that is not installed, one over its high watermark and one whose disk could not be read. It now passes only when the reclaim script, its service and its timer are installed and the disk is measured below the high watermark. A used or free figure that `df` does not give is `unmeasured` and fails. With `state: absent` the check passes only when none of the three files is left. `forjar apply` runs the same check after it applies a resource, unless `FORJAR_VERIFY=warn` is set, and `apply --refresh` applies a budget again when its check fails.

The next `forjar apply` after the upgrade updates every present `disk_budget` once and runs one reclaim pass, which deletes when the budget is over its limit. An absent one only runs its removal again.

**The `forjar` library's `Commands` enum has three new variants.** They are `Find`, `Observe` and `PermissionDeny`. Code that matches `forjar::cli::commands::Commands` without a wildcard arm no longer compiles until it handles them. The modules `forjar::core::find_query` and `forjar::core::host_observe` and the function `forjar::core::find_walker::walk_each` are new. The public structs `DiskBudgetSpec` and `DiskBudget` in `forjar::core::types` have two new fields, `inode_high_watermark_pct` and `inode_target_used_pct`; code that writes out every field has to add them.

**pmcp updated to 2.27.2**

**The `forjar-contracts-macros` crate 0.31.3 refuses contracts it used to drop.** When a build script sets `CONTRACT_BINDING_SOURCE=binding.yaml`, a `#[contract]` for which it emitted no variable is now a compile error. Once a build script has emitted a `_PRE_COUNT` or `_POST_COUNT` variable, a count that is not a number, a missing condition or a condition that is not a Rust expression is a compile error too. 0.31.2 left the assertion out without a message for a count that is not a number, a missing condition and a condition that does not split into Rust tokens; a condition that splits into tokens but is not an expression it passed on to `debug_assert!`. Without these variables nothing changes.

### Fixed

**The `disk_budget` reclaim pass now ends at a signal, and its FAILED line names what was not measured (#2423, #2425).** A signal ends the pass with exit code 143 for SIGTERM and 130 for SIGINT, one log line with the reason and the bytes reclaimed so far, and no later rule. Before, its cleanup removed the list of open files and the pass went on, so a directory that a running process was using could be deleted. The shell acts on a signal when the running command returns. A signal sent to the shell alone during a delete waits until that delete is logged and counted; a stop of the whole process group also ends the delete, which is then logged as failed. A signal that arrives before the heartbeat is written leaves no heartbeat. When a pass ends NOT MEASURED, its FAILED line names what was not measured first, for example `idle check NOT MEASURED (timed out)`; before, it always blamed `df`. A rule that scans also logs how many entries it examined and removed.

**`forjar build` could report a cache hit for an image whose inputs had changed (#2324).** The cache key joined paths, contents, layers, base fields, build steps and entrypoint arguments without lengths. Each now carries its length or count. The first build after the upgrade misses the cache once.

**apt packages installed for two architectures could at random count as absent (#2373).** `state: absent` could leave them installed, `present` could reinstall, and `present` and `latest` could fail with "is not installed". The apply scripts now read all of the `dpkg -l` output.

**The library's lockfile pin check reads the versions the package itself depends on (#2389).** A pinned version that only another crate pulls in no longer hides that the direct dependency has moved to a different one. `verify_toolchain_pins` now also refuses a pinned crate that the package does not depend on directly, and a `Cargo.lock` whose entries do not name exactly one package.

**Four `forjar status` reports no longer treat an impossible date as a readable one (#2328).** A month of 13 or more in a lock file's timestamp made some reports panic. `--fleet-resource-staleness-report`, `--fleet-apply-cadence`, `--fleet-resource-apply-lag` and `--machine-resource-freshness-index` now refuse an out-of-range date or time. The first three say the age is unknown (`null` in JSON) for any date they cannot read, and the staleness report marks that machine stale. The freshness index scores such a date 0. Before, the first three showed age 0 for text they could not parse, such as `not a date`, and a computed age for an impossible date such as 30 February.

**The release job that builds the macOS binaries no longer edits the login profile (#2427).** It installs Rust with `--no-modify-path`, so it leaves alone the login profile of the account on a machine that is kept between runs.

`forjar-contracts` 0.31.4 differs from 0.31.3 only in test code. Other CI, release workflow, test and unpublished board crate changes are not listed.

## [1.35.1] - 2026-12-17

Patch release after v1.35.0. v1.35.0 was tagged but not published to crates.io, and its GitHub release is still a draft. Changes since v1.35.0 are listed below by kind.

### Added

**gate comply reports rule C1 and C2 for each gate (#2073, #2109).** Text output is `GATE <id> C1 PASS` or `GATE <id> C1 FAIL <reason>`, and `--json` prints one row per gate and rule. A gate id and `--all` cannot be combined. The exit code is 1 if any row fails. Otherwise it is 2 if nothing was evaluated or any row is NOT MEASURED, and 0 only when every row passes. Rule C2 is always NOT MEASURED until a generator is named, so no run exits 0 in this release.

**gate verify-proof accepts the expected repository, workflow and ref (#2108), but never succeeds.** The new `--repository`, `--workflow` and `--ref` flags name the claims a token must carry. With no flags, a token that claims a real repository is refused. Every run exits non-zero, because the command does not yet verify a bundle.

**Policy metric thresholds warn on apply when `policy.metrics_dir` is set (#2089, #2096).** The keys `metrics_max_apply_duration_s` and `metrics_max_drift` are accepted by the parser (#2096). The warning runs only when `policy.metrics_dir` is set, which is not the default. When it is set and an apply breaches a threshold, forjar prints a warning to stderr. The apply result and exit code do not change, and an unset threshold never breaches.

**Cloud resources accept aws_account, aws_region and adopt_overwrite (#2174).** An unset `aws_account` or `aws_region` is left out of the serialised resource, so resources that do not set them keep their desired-state hash. `adopt_overwrite` does not change the desired-state hash. No apply step acts on these keys yet: `aws_account` is checked only by the `iam_role` validator, which refuses every `iam_role`.

**Resources accept a `cb_buildspec` key that names a buildspec file (#2177).** The file's content is part of the desired-state hash, so editing the file changes the planned state of the resource. A relative path is read from the directory forjar runs in. An unreadable file does not fail the plan; the read error is hashed in place of the content. No apply step reads the key yet, and resources without it keep their hash.

### Changed

**The minimum Rust version is 1.91.0 (#2209).** `rust-version` moves from 1.89.0 to 1.91.0, so `cargo install forjar` needs Rust 1.91 or later.

**pmcp moves to 2.27, and pforge-runtime to 0.2.2 (#2209, #2211, re-applied in #2218).** pmcp moves from 1.20 to 2.27, [a security release](https://github.com/paiml/rust-mcp-sdk/releases/tag/v2.27.0). pforge-runtime 0.2.2 drops pmcp 1.20, so Cargo.lock has a single pmcp entry, 2.27.0.

**The default build no longer links openssl-sys (#2188, #2211, re-applied in #2218).** The default `cli` feature no longer enables the direct openssl dependency, and with pforge-runtime 0.2.2 the HTTP client uses rustls. The `tls` and `vendored-openssl` features still enable openssl.

**`forjar mcp` now exits when its client closes stdin (#2209).** Under pmcp 1.20 the server kept running after end of input, so each disconnected stdio client left a process behind. It now exits with status 0.

**iam_role resources are still refused in this release (#2176, #2184, #2183).** Every iam_role resource is refused at parse time, so no iam_role config is accepted yet. The apply script for a guarded type refuses to generate (#2183).

**The action guard reads only SGR colour and OSC escapes (#2018).** The guard refuses action output that prints a gate verdict. A line that contains any other escape sequence, a C1 control character or a bidi control character is also refused. Other control characters and non-ASCII characters are dropped before a line is read, and a line that had anything dropped, including an SGR or OSC escape, is refused if the rest contains `GATE`. A line with nothing dropped is refused if its first word is `GATE`. Each line is judged alone.

**Dev and test profiles no longer set `panic = "abort"` (#2143, #2159).** They now unwind, but a panic in the forjar binary still stops the process: its panic hook prints the default message and then aborts. Release builds are unchanged. Local dev and test builds also use incremental compilation (#2159).

### Fixed
- Gate runs build on Apple targets (#2063). For a non-root caller there, when supplementary groups cannot be read, `gate run` is stricter about files that are neither owned by the caller nor in the caller's effective group: it runs them only when the group and other classes both grant execute.
- Release: the musl toolchain step uses an installed `musl-gcc` when present, and installs `musl-tools` only where sudo works (#2093). On the `x86_64` musl leg, the job fails with a clear message when `musl-gcc` is missing.

**The disk-budget reaper fails closed on unmeasured figures (#2070, #2077, #2082, #2101).** A `df` figure that is not a plain integer, or a Use% above 100, is NOT MEASURED, and the pass does not count the budget as met. In execute mode (`FORJAR_BUDGET_EXECUTE=1`, set by the systemd unit), an unmeasured figure ends the pass with exit 1, and its status record writes null for that figure. An unmeasured figure does not make a dry run fail, and a dry run writes no status record. The state query reports `disk_budget_tier=unmeasured` when Use% is not a whole number from 0 to 100, or Available is not a number (a negative Available counts as 0). Walks are clamped to what is left of the pass deadline (#2070).

**Disk-budget timeouts and clock failures no longer remove the bound (#2075).** An invalid `FORJAR_BUDGET_FIND_TIMEOUT` falls back to 120 seconds. The pass deadline runs on the system uptime clock, so a wall-clock change does not move it. It defaults to 1500 seconds; `FORJAR_BUDGET_PASS_SECS` overrides it, and `0` ends the pass at once. An unreadable clock, or a system without the `timeout` command, stops the pass as NOT MEASURED before any walk or delete, with exit 1 in dry runs too.

**A release build leg with no archive fails the release (#2098).** The build upload fails when a leg produces no file, and the checksums job fails unless there is one archive for every build target.

**`forjar prove` keeps a leading `..` on relative paths (#2194).** `../x` and `x` no longer normalise to the same path.

**apply --plan-file locks only the machines in the plan (#2154).** Machines outside the plan selectors or PlanScope are no longer locked.

## [1.35.0] - 2026-12-12

Minor release cut from `main` after v1.34.3. It cites the 340 pull requests merged to `main` since v1.34.3, by PR number. A PR that was reverted is cited once, in the revert note under Changed.

### Added
- `action` resource type: schema and validate rules (slice 1) (#1933).
- `gate` resource type: schema and validate rules, refusing foreign fields, an id mismatch and a missing contract (#1911, #1916); a typed gate refusal (#1914); a gate script verdict read that fails closed (#1920); `run_gate` spawns the gate script, and a timeout kills its process group (#1929); a pure per-gate scorer (#1934); a proof bundle, digest and red-cause check (#1935); the GATE-FLOW-001 manifest, runners, falsifiers and must-pass list (#1813).
- `gate` comply rules C1 to C6: C1 and its exit code (#1953, #2006), C2 (the committed script equals a fresh generation, #1973), C3 (one predicate, with an unmeasured case, #2005), C4 (proof freshness over every gate, #1996, #2032), C5 (every action has a guarding gate in `depends_on`, #1969) and C6 (host tool digests equal the repo pins, #1982); a failed C5 check is a validation error (#1972).
- `gate` score: a per-gate score in JSON form (#1951); a bad-run count becomes a 0 to 100 credit (#1980); mutation-kill and run-time credit (#2034); a deleted falsifier does not raise falsifier credit (#2043); deleting a gate never raises the repo total (#1959), and repo scores are clamped to 0 to 100 before they are summed (#1967).
- `gate` runs and drift: a green run must pass before a red run counts (#1960); a dependent does not run unless its gate passes (#2014); `run_timeout` and `params_unsupported` (#2002); a `completion_check` body is refused and drift is reported as UNMEASURED (#2029); drift compares the regenerated script byte for byte (#2003).
- `gate prove` and `verify-proof`: the proof check compares the signing token claims (#1995), including JSON escapes (#2045); a bundle made for another gate is refused (#2044), and an unsigned bundle is refused on load (#2035); freshness compares the bundle with the current hashes (#1985); the tool set requires a digest for forjar, bashrs, pv and each measured tool (#2007); a falsifier replaces exactly one whole line (#1988), and its diff shows that line as a unified hunk (#2052); each refusal names the step that failed (#2051).
- `action` guard: an action runs only if its gates allow it (#1950, #2030); an action whose output prints a gate verdict line is refused (#1957), including output with a BOM, CR or ANSI prefix (#1966), a whole CSI sequence (#1989) or hidden bytes that mention GATE (#1974); a committed script that differs from its generated bytes is refused (#1994); each guard reason has its own refusal message (#2031).
- `forjar pool plan` subcommand: arguments, dispatch, a run handler with an injectable reader and writer, and a JSON wire format for the pool snapshot and actions (#1909, #1915, #1919); CLI and binary-level tests for it (#1928, #1931).
- Serverless resource types `sqs_queue`, `iam_role`, `lambda_function` and `lambda_url`: types, parser fields and validation; check, apply and convergence scripts; a deterministic Lambda zip builder, publish and alias apply (#1642, #1655, #1717, #1735, #1749, #1751, #1768, #1770, #1771, #1776, #1782).
- Provider-neutral serverless model (FJ-SERVERLESS-001): function, queue, workflow and webhook types and validation; a Provider trait and registry; a local queue with DLQ and replay; a workflow runner with rollback; a Lambda Runtime API emulator; W3C traceparent and X-Ray ids; SHACL shapes; an RDF emitter; a `forjar new` function scaffold; contract and mutant suites (#1600, #1601, #1604, #1774, #1778, #1777, #1780, #1775, #1732, #1736, #1769, #1772, #1783, #1785, #1786, #1789, #1790, #1791, #1792, #1793, #1794, #1795, #1796, #1797, #1799, #1800, #1801, #1802, #1803, #1804, #1805, #1806, #1807, #1808).
- Merge-queue model (M01 to M10): the schema and N18 to N23 shape validators, the CI throughput model, behaviour contracts C-14 to C-18 and C-25, a state fold with LRU lineage, a batch builder, canary monitors, a staged rollout gate, a red-batch bisector, a speculative scheduler, a sealed journal and a replay verifier, and a pure serial reconciler with a shadow-check CLI (#1747, #1809, #1810, #1812, #1817, #1824, #1826, #1837, #1840, #1841, #1845, #1846, #1851, #1852, #1854, #1855, #1857, #1858, #1861).
- Per-host metric files: thresholds (#1547), and the metric file is written on apply (#1936).
- Apply history store, append-only (#1568).
- `bootable_media` `media_device` target validator (#1829).
- `forjar-agent` and `forjar-arbiter` workspace crates, skeletons with no behaviour yet (#1578, #1588); `forjar-agent` also ports the receipt path (#1581).

### Changed
- Container transport: `cap_add` grants one named capability instead of `privileged` (#1713).
- `validate` refuses duplicate explicit policy ids (#1527) and a policy rule that names a field the evaluator never reads (#1509); a rulebook's conditions are reported as not evaluated (#1487).
- `bench_update.py` rewritten as bash and jq; the repository carries no Python for this (#1528).
- Dependencies: serde_json 1.0.157 for RUSTSEC-2026-0649 and -0650 (#1784); rustix 1.1.6 for RUSTSEC-2026-0486 (#1587).
- Dependencies: serde, serde_core and serde_derive 1.0.230 (1.0.229 is yanked) (#1943).
- Dev and test builds: `debug = 0` and `incremental = false`, with slimmer streaming buffers, cut compile and fixture memory (#1779).
- Release and CI: one three-state verdict for the PR gate (#1548); PR-event jobs routed to their own runner set (#1670); release jobs carry their own runner label (#1651) and the release and signing CI checks are restored (#1666); the changelog wording of that entry is plain (#2058); DP-1 and DP-5 provenance enforced at release, `nightly.yml` retired, and the GitHub release published with `--latest` (#1753, #1762); R32 red-main refuse guard and continuous binary release spec (#1746, #1729); PR-level Gate Verdict no longer writes to `main` HEAD (#1818).
- CI gate blockers are build/test, lockfile and lint, with heavy rows on main only (#1592); the falsification and guard tests are pinned to that shape (#1609, #1619).
- Internal tooling: a model registry entry (#1591); dogfood PR-window scans no longer rescan with jq or fork git repeatedly (#1743); dogfood `binary.sh` and `comply-count` no longer need python3 (#2013, #2015, #2020).
- Reverts that undid merged work (#1606, #1664, #1737, #1820, #1821, #1828) are not listed separately. The PRs they undid (#1549, #1652, #1733, #1819, #1825, #1815, #1816) were re-landed or superseded in the entries above; the M03 and M08 work was re-landed in the merge-queue entries above.
- Documentation: README rewritten around provable IaC and loop engineering (#1705); FJ-SERVERLESS-001 and FJ-USF-001 specs (#1576, #1577, #1745); contributing note on the roadmap ticket for gate T (#1823); roadmap aliases (#1741, #1773); host_metrics claims matched to code (#1569); surface audit rows for pool (#1922), and for `gate` and `gate verify-proof` (#2039); changelog PR citations (#1949); the merged pull requests the 1.35.0 section misses (#2056).
- Tests and file-health splits, no behaviour change: direct unit tests, pins and dogfood counts (#1353, #1357, #1360, #1361, #1365, #1480, #1481, #1482, #1491, #1502, #1503, #1504, #1505, #1506, #1644, #1668, #1673, #1674, #1677, #1678, #1679, #1681, #1683, #1686, #1688, #1691, #1692, #1697, #1700, #1708, #1709, #1715, #1719, #1721, #1725, #1731, #1767, #1850, #1863); drift count machine-filter and dedupe tests (#1941); file-health split of apt-version tests (#1704); the running-binary guard test stages a version-reporting cargo fixture (#1948); the `gate` tests have one case per UNMEASURED result (#1958), and a non-PASS green is refused before a wrong-cause red is judged (#1968); the action guard's hidden-byte checks are pinned by tests (#1981); the toolchain pin test checks the real manifest and lockfile and passes without `rust-toolchain.toml` (#2037).

### Fixed
- Secrets: resolved secret values are withheld from plan, preview, show, codegen, transcripts, the destroy log, outputs and run (#1337). This closes the known leak noted under v1.34.3.
- Neutral model fails closed: `deny_unknown_fields` on every wire struct (#1867, #1869, #1872, #1873, #1874, #1876, #1877, #1878, #1879, #1880, #1881, #1882, #1883, #1884, #1885, #1886, #1887, #1888, #1889, #1890, #1891, #1892, #1893, #1894, #1895, #1896, #1897), blank, padded or duplicate ids, SHAs and required checks refused (#1856, #1859, #1860, #1862, #1864, #1865, #1866, #1870, #1871, #1875), overflowing throughput rates refused (#1868).
- Neutral model: a `/next` socket is dropped before the outcome is handled, and a BTreeMap cycle test is fixed (#1798).
- Merge-queue model: M09 freshness comes only from a clean post-clear snapshot (#1835); M05 trace wire names are stabilised and the ChecksPending re-run is tested (#1847); the CLI leaves are bucketed and the error sites are typed (#1756).
- Destroy and undo: a multi-machine resource is destroyed on every machine (#1574); undo destroys only where the resource is gone (#1572); a machine whose lock lost the resource does not hold it (#1615, #1645); undo refuses an unreadable generation lock (#1614) and verifies `.b3` seals before the first destroy (#1623).
- Cargo: a pinned version is read back before convergence, including the path-install arm (#1932, #1939).
- Gate: the script resolves against an absolute directory, so a relative cwd works (#1940); a red main gate cut and dogfood guards unstuck (#1626, #1727, #1760); a failed run, check-run or failed-log read is unmeasured, not infra; a docker stopped-apply test asserts the fail-closed script (#1662); a lookup for the file a pinned tool resolves to, following PATH execute permission for the process's user and groups, is added; no `gate run` verb calls it yet (#2054).
- Import: file ids are unique and include the parent directory (#1531, #1536); service resources carry a name (#1530); cron lines split on any run of spaces or tabs (#1533); removed dpkg packages are not imported (#1535); an unknown `--scan` type is an error (#1534); the imported cron command is quoted (#1532); only installed packages are scanned (#1529).
- Shell quoting: user values are one shell word (#1545); service names are escaped (#1544); `usermod` is not emitted with nothing to change (#1540); `wasm_bundle` quotes paths and groups and honours `state: absent` (#1519, #1520, #1521, #1643); `task` `bash -c` commands are quoted (#1625).
- Mount and network: `absent` removes only the exact fstab mount point (#1523); `check` of an unmounted state matches apply (#1539); network absent state and ufw rows (#1522); `fs_type: bind` uses `mount --bind` (#2004).
- Cron: a range with a step is accepted (#1493); `check` of `absent` passes when the job is gone (#1537).
- GPU: `exclusive_process` sets nvidia-smi mode 3 (#1492); `state: absent` defines SUDO before use (#1541).
- Package: an apt minimum version is honoured (#1723); an apt package with a declared version installs when it differs (#1703); the uv pin check matches the whole tool name (#1489).
- Files and models: owner-writable staged copy when a mode is declared (#1526); a `~/` model source and default cache dir expand under HOME (#1542, #1543); `github_release` skips checksum and signature sidecars (#1525).
- Task: drift state hashes artifacts under `working_dir` (#1629); `health_check` honours `m` and `h` timeout suffixes (#1570).
- Webhook: a refused delivery is forgotten so its retry is not answered as a duplicate (#1508); the delivery id comes from the recomputed digest (#1499); the replay guard keeps entries for two tolerances (#1498).
- Invariants and triggers: deny and assert follow the evaluator's verdict (#1571, #1573); a trigger runs only the named rulebook (#1515).
- Promotion events are recorded in `events.jsonl` (#1514); metric threshold counts are keyed by name, operator and value (#1490).
- State: `user_version` is stamped on a new database and a newer schema is refused (#1507).
- Distribution: Homebrew formula strings are escaped (#1494); the deb Architecture follows the target (#1488); the GitHub Action downloads the declared asset name (#1486).
- Images and bootable media: `extract_iso` fails when nothing is extracted (#1761); a disk in use or holding a storage member is refused (#1831); the target validators return `ForjarError` (#1832).
- `lambda_function` returns typed `ForjarError` from spec validation (#1739); the hermetic fake zip shim in tests (#1787, #1788).
- `sqs_queue` state query reports declared tags and redrive policy (#1764); stderr stays out of state values (#1738); the redrive apply script passes the I8 gate (#1766).
- Pool: sweep and interruption errors implement `Display` and `Error` (#1495); label sets are normalised (#1848); `max_age_secs` is clamped to the 12 h hard TTL (#1830).
- Benchmarks reject NaN and infinite baseline durations (#1695).
- The state lock path routes through `lock_file_path` (#1706); a shell-based cache guard no longer lets seven bypasses through (#1742).
- `replay` renders the matched line as `N/M` (#2012); `explain` resolves `data:` sources before templates, as `show` does (#2016); `comply-count` refuses control bytes in strings and a bare word in a value (#2027).

## [1.34.3] - 2026-11-30

Patch release cut from `main` after v1.34.2. It carries the 40 non-merge commits merged since v1.34.2 (PRs #1256 to #1335).

### Added
- `ami_bake` resource type: parser, validator, spot builder plan, backend trait, register tags and an old-AMI cleanup policy (#1303, #1306, #1310, #1314, #1266 slices 1-3, #1321). It cannot be applied yet: it has no check, apply or state-query script, and the backend trait has only test fakes.
- `ec2_spot_seat` resource type (#1262, #1269).
- `cloud_instance` fleet launch T1: types, zones, count and cap (#1265, #1273); an `Owner` tag beside `forjar-owner` (#1272).
- RAID reaper: a bash reaper for RAID tmp and worktrees with alarm and weekly report (#1256). The existing `disk_budget` resource gains `ttl_tree` and `idle_days`, with falsification tests (#1284).

### Fixed
- `plan` withholds the content diff of a resource that is `sensitive: true` or whose content contains the unspaced `{{secrets.` form (#1323), and resolves params in the content diff (#1288). **Known leak, not fixed here:** a spaced `{{ secrets.name }}` reference without `sensitive: true` is still resolved and printed by `forjar plan`. Mark such resources `sensitive: true` to withhold the plan diff. The fix is tracked in #1337, which also covers other output paths.
- Gate E also requires the head-bound store receipt (#876, #1325).
- `uv` pinned version is part of the check (#1331).
- Phony targets converge after a run (#1299).
- Nightly: Linux legs pinned to docker-capable runners so release is not skipped (#1278).
- Build script no longer watches the package root or missing git paths (#1261).
- Musl target install fails loudly in CI (#1300); behavior job timeout raised from 15 to 30 minutes (#1298).
- Dogfood expects 26 with `ami_bake` and `nas_archive` named (fixes red main, #1313).
- Per-machine state locks are independent (FJ-LOCK-001, #1329).
- Fixture bare origin uses `main` (F6-1455-a, #1330).

### Changed
- Continue-on-error comments corrected for upstream jobs (#1257, #1259).
- Dogfood canary receipt shape for zero-refuted review rounds (#1280).
- Nightly guard bypasses closed: quoted `#`, `TOKEN` key case, `GITHUB_ENV` heredoc, `env -u` (#1286).

### Documentation
- README `forjar make clean` claim dropped and its gate D pin removed (PMAT-189, #1296).
- Post-merge non-author review receipts for the v1.34.2 window, batches 1-6 (#1304, #1308, #1315-#1318, #1320); FAIL-row fix status (#1319); quorum receipt status (#1301).
- Gate T roadmap rows and aliases for merged PRs (#1293); release goal booked for v1.34.2 and next goal v1.34.3 (#1276).

## [1.34.2] - 2026-11-17

Patch release cut from `main` after v1.34.1. v1.34.1 and v1.34.0 were tagged but are not published to crates.io;
this release carries everything in them and everything merged since. The section below covers the 48 PRs merged
after the v1.34.1 tag (`git log v1.34.1..origin/main --first-parent`). Numbers are marked: `PR #n` is a merged pull
request, `issue #n` is an issue, and `PMAT-n` is a roadmap ticket. Behaviour changes have a paragraph and a row in
`docs/audits/crux-1.34.2.md`; the rest are one line each.

**`s3_bucket` declares one private S3 bucket as state (PMAT-1242; PRs #1243, #1244).**
New resource type `s3_bucket` with fields `s3_bucket`, `s3_region`, `s3_private`, `s3_sse`, `s3_tls_only`, `s3_versioning` and `s3_noncurrent_expire_days`. The generated scripts shell out to `aws`; check and state query ask AWS and never read the lock, apply creates the bucket on a 404 and reads every property back, and `state: absent` is refused. The canonical desired-state hash does not move: every new `Resource` field skips serialising when unset (`skip_serializing_if = "Option::is_none"` in `src/core/types/s3_bucket_types.rs`), so no existing resource replans. See `docs/book/src/03-resources.md` and `examples/s3-bucket.yaml`.

**Upgrade note: the canonical desired-state hash moved again (PMAT-1143, PR #1227; repinned by PMAT-1230).**
`Resource` gained `network` (the docker `--network` mode). `Resource` has no `skip_serializing_if`, so the field serialises as `~` on every resource and every recorded lock hash stops matching: each resource replans as `Update` once after upgrading, then converges. A one-time fleet re-converge, same class as the PMAT-560 and #406 moves.

**PR Gate no longer runs on `pull_request_target` (PMAT-913, PR #935).**
`pr-gate.yml` triggers on `pull_request` and runs only for a same-repository head. A new job,
`no-pull-request-target`, fails a PR whose workflow files use the `pull_request_target` trigger, and runs
again on every push to the PR. Falsifier: `tests/falsification_no_pull_request_target.rs`.

**`cloud_instance` declares one AWS spot instance, inert until gated, with image, placement, storage, user-data and profile pins (PMAT-861; PRs #1025, #1097, #1101, #1142, #1145, #1127).**
`apply` refuses unless a parity-gate file, a budget cap and a kill switch are declared and pass. New fields pin the
machine image (`cloud_ami`, PR #1097), where the instance lands (subnet, security groups, zone, PR #1101), the root
volume, data volume and volume tags (PR #1142), user-data from a declared file passed by path (PR #1145), and an IAM
instance profile by name (`cloud_instance_profile`, PR #1127).

**`cloud_instance` `apply` launches with a deterministic client token, adopts, prints the id; its generated script exits 75 on capacity (PMAT-861; PR #1146; issues #1134, #1135, #1136, #1137).**
`apply` passes a client token derived from the launch parameters and the UTC day to `run-instances`, adopts an
instance found by that token after a failed or unusable launch (a failed lookup is an error), reads the id's state
before reporting it, spends the token of a dead or forgotten box and chains to the next token (at most 32 calls,
then `REFUSED: launch-token-chain-exhausted`), prints `launched <id>` or `adopted <id>` as the last line, and the generated script exits
75 on an AWS capacity error code. It is the script, not `forjar` itself, that exits 75; and `forjar apply`
reports that resource as failed with `exit code 75 — the command FAILED` (`src/core/executor/failure_text.rs`). Other AWS
errors keep their own exit code.

**`cloud_instance` `destroy` fails closed and checks spot request ids before terminate (PMAT-861, PR #1102; issues #1095, #1096, #1098).**
The spot-request lookup and the post-terminate re-lookup are checked: a failed query is an error, never
"destroyed". Every looked-up spot request id must be `None` or `sir-` plus exactly 8 lowercase alphanumerics
before anything is terminated; a malformed id exits non-zero with no terminate and no cancel call.

**`cloud_instance` refuses a bad or unresolved templated value before any provider command (PRs #1036, #1063, #1120, #1126; issue #1044).**
Lookups are hardened against blank, glob and loose spot-id replies; `lookup_ids` passes the I8 gate and resolved
names are checked for uniqueness; a templated field no longer hides a bad literal sibling at parse time; a template
that resolves to a bad value, or is still unresolved at code generation, produces no provider command.

**`github_release` `check` verifies a declared checksum and asserts the pinned version before running the binary (PRs #1068, #1066; issue #1049).**
A declared `checksum:` (hex sha256, optional `sha256:` prefix) must match the installed file, whatever the tag, and
is verified before the binary is executed; a malformed value diverges and never reaches the script. A pinned
version must equal the version the live binary reports; a file that cannot run, or reports only on stderr, is not
converged. With no pin or checksum the presence-only check is unchanged.

**`github_release` `apply` refuses a pin older than the live binary, reading the version as `check` does (PR #1073; issue #1067).**
`apply` reads the live version with the same reader `check` uses, so a stderr-only version or a failed run is
handled the same way, and refuses to install a pin older than the binary on the box.

**A `copy` op cannot SIGPIPE (PR #1144; issues #1122, #1124, #1125).**
The delta-patch copy step read the basis as `tail | head`, which took SIGPIPE (exit 141) under `pipefail`. It is now
`head | tail`, so no writer closes early. The same PR makes a lock-writer test and two ETXTBSY tests robust.

**An unpinned cargo package is cached under its resolved upstream version (PR #1058; issue #1048).**
The cache key used the literal `latest`, which never changes, so a stale build was reused after upstream published.
The script now resolves the newest published version with `cargo search` and keys on it; if it cannot resolve one
(offline, registry error, no exact match, an odd value) it warns on stderr and builds without the cache. A pinned
version keeps its key and its script.

**The default `inode_pressure` watch skips `/proc` and `/sys` pseudo-filesystem masks (PR #1094; issue #847).**
With no `mounts:` listed, the watch judged `/` and every tmpfs, including the read-only tmpfs a container mounts
over `/proc/acpi` and `/sys/firmware`, which `df -i` reports at 100%. Those are now skipped, on a path boundary
(`/process` and `/sysroot` stay watched); a mount listed in `inode_pressure.mounts` is always judged.

**The pre-push hook blocks only on `cargo fmt`; the other checks warn (PR #1108; issue #859).**
`cargo check`, clippy, `cargo test --lib` and the quorum gate still run and print `WARN`, but a failure no longer
blocks the push. Only a formatting failure does.

Also merged since v1.34.1, one line each from the merge subjects:

- Runner pool: planning functions only, pure and not wired into any command or workflow (no caller outside `src/core/mod.rs`): scale decision (PR #1071), JIT runner config request (PRs #1138; issue #1114), reconcile plan (PR #1118; issue #1116), interruption grace and orphan-host sweep (PR #1140; issue #1115). They add no behaviour yet.
- Errors: typed `ForjarError` with a declared class in `cli/image_cmd.rs` (PR #1104), registry push helpers (PR #1103; issue #1078), build runtime and exec layer (PR #1088), conda readers (PR #1084), refined-type constructors (PR #1085), data-source resolver helpers (PR #1089) and six untyped error sites typed, ratchet ceiling 778 to 776 (PMAT-1117, PR #1119).
- Refactor: cron and network validation split out of `resource_types.rs` (PMAT-1045, PR #1054).
- Tests only: retry test no longer depends on the host's ssh behaviour (PR #1105); host-independent fixtures for two integration tests (PR #1107; issue #858); the controlmaster falsifier answers the inode pre-check (PR #1072); the private `CARGO_HOME` guard sees cargo run through a script (PR #1106); unused test imports dropped in `ami.rs` (PRs #1099, #1100).
- CI only: every `apt-get update` and `apt-get install` in the release, binary-release and nightly workflows passes `-o DPkg::Lock::Timeout=600`, with `scripts/apt-lock-timeout-guard.sh` checking for a bare call (PMAT-492, PR #951; issue #492); release timeouts, glibc floor and pv binding fixes (PR #1061; issue #913); reusable CI jobs run on the X64 clean-room runners (PR #1091); opt-in burst-x64 runners for `pull_request` jobs, off by default (PR #1026); `kani` and `lean` proofs no longer pin the intel host (PR #1087); workflow-shape rule 2 and the fleet `runs-on` tests match the current rulings (PMAT-1059, PR #1062).
- CI only: the `ci / gate` roll-up job is pinned to a light gate seat by a `sovereign-ci.yml` pin bump (PMAT-1149, PR #1151); no behaviour change.
- Security only: `Cargo.lock` takes quinn-proto 0.11.19 and quinn-udp 0.5.16, which clears three RUSTSEC advisories that `cargo audit` reported on the previous locked versions; no source change (PMAT-1153, PR #1154).
- Security only: `deny.toml` and `.cargo/audit.toml` each gain one dated ignore row for RUSTSEC-2026-0543 (chrono is unmaintained; forjar calls no chrono API, the crate is locked only through two dependencies), with a review-by date and a new test that fails if the row, its date or the set of chrono dependents changes; no source change (PMAT-1155, PR #1156).
- Repository only: the dogfood quorum store receipt, step A1 (`scripts/dogfood/lib/store.sh`), is added and wired to no gate, so gates E and R do not read it yet (PR #1148).
- Gate T and release tooling (no `forjar` behaviour change): T8b exempts a row whose `crates_io: unpublished` the live crates.io index confirms (PMAT-1150, PR #1237); `pr_ticket_aliases` maps a PR that names no ticket to its row (PMAT-1235, PR #1238; PR #944); the release window is read past one 200-PR page (PR #1212), is stated once (PMAT-1174, PR #1224) and gate R Arm 5 reads it through the paged reader (PR #1221); `release-goal.sh` books the v1.34.1 cut (PR #1218).
- Fixes and features merged after the first pass: golden desired-state hash repinned for `Resource.network` (PMAT-1230, PR #1231); orphaned-runner cleanup deregisters idle runners on unlisted hosts (PMAT-1139, PR #1228); file-ticket helper and nightly triage count (issue #1141, PR #1229); seven `cloud_instance` validators typed (issue #858, PR #1226; PR #1220); post-merge review defect packs 1 to 7b (PMAT-1180 to PMAT-1199; PRs #1202, #1203, #1204, #1205, #1207, #1209, #1211).
- CI only: PR #1233 (seven #858 integration falsifiers wired into `ci.yml`, PMAT-1232), #1225 and #1219 (burst and spot opt-ins), #1217 (read-only token on three jobs), #1222 (kani and lean on prover runners, issue #881).
- Repository only: dogfood receipts batch 4 and nightly roadmap lint (PMAT-1169, PMAT-1179, PR #1223); post-merge quorum receipts (PRs #1175, #1201); `release: prepare v1.34.2` (PR #1152).

## [1.34.1] - 2026-11-13

Patch release for the `--resource-timeout` fix below (PMAT-992), which the
v1.34.0 clean-room run on `rust:1.95-slim` found. It is cut from `main`, so it
also carries everything merged after the v1.34.0 tag, listed after the fix.
Two of those entries change behaviour a script may depend on: `forjar secrets
encrypt` no longer takes the secret as an argument (PMAT-893, #895), and
`command:` on `type: image` is now a build step, not the entrypoint (PMAT-989).

**`--resource-timeout` bounds the apply on a host with no `kill` binary (PMAT-992, #992).**
The timeout path killed the script's process group by spawning the external
`kill` program and discarded the error. An image without procps
(`rust:1.95-slim`) has no such program, so nothing was killed and a 2 s timeout
waited out a 30 s script. The group is now signalled by syscall (`killpg`), as is
the pepita namespace teardown. Group 0 (forjar's own) and PIDs 0 and 1 are
refused.

**`apply --check` resolves `{{secrets.*}}` through the manifest's `secrets:` provider (PMAT-1011, #1011).**
`check` resolved each resource's templates with the default secrets config, so it
read `FORJAR_SECRET_<NAME>` and failed `secret '<name>' not found` for any resource
using a `sops`, `op` or `file` provider, while `apply` and `--dry-run` resolved it.
`check` now passes the manifest's `secrets:` block, as `apply` does (infra#4181).
`forjar test` has the same call and is not changed here.

**A file resource stages to a per-run name, not a fixed one (PMAT-638, #638).**
The atomic replace staged every write at `<path>.forjar-new`, a name any writer
in the same directory could open between the `rm -f` and the `mv -f`. The script
now stages at `<path>.forjar-new.$$` (the shell's PID). A PID is still guessable
and an apply that dies before the `mv -f` leaves its `.forjar-new.<pid>` behind;
both are accepted and stated in the code. A `completion_check` declared on a
package resource is now part of its check verdict (#694). The generated-script
lint corpus now exercises `state: file` with `content` and with `source`.

**build.rs resolves `contracts/` when it runs, not when it was compiled (PMAT-194, #456).**
`env!("CARGO_MANIFEST_DIR")` is expanded when the build script is compiled, so a
reused build-script binary (same `CARGO_TARGET_DIR`, another checkout) read the
old checkout's `contracts/` and panicked. It now reads the variable at run time
and re-runs when it changes. The CI step that runs the vendored `forjar-contracts`
suite (#452) is not part of this change and is not measured by CI.

**`forjar build` layers the base image its config declares, and fails when it is absent (PMAT-989, #989, IMG-001).**
An image resource with `image: <base>` used to read the base layout only to print
its summary and then build a scratch image, exiting 0. The build now loads the
layout at `state/images/<base with ':' and '/' as '_'>`, puts the base layers
first in the manifest, copies their blobs into the output, and includes the
base's identity in the build-cache key. A declared base that is absent,
unreadable or missing blobs is now an error that names the reference, the
directory and the `skopeo copy docker://<ref> oci:<dir>` command that supplies
it, and nothing is written. `--json` gains `base` and `base_layers`, and
`layer_count` counts the manifest's layers (base + built). The `--sandbox` path is not
part of this change.

**`forjar build` executes `packages` and `command` into a layer on the declared base (PMAT-989, #989, IMG-001 3/N).**
An image resource's `packages` and `command` were never run: the layers held only
the declared `path:` files (or a marker file). The build now starts a container
from the declared base, installs the packages with the script `forjar apply`
uses, runs `command`, captures the filesystem changes as one extra layer
(sorted, epoch mtime, runtime-volatile paths normalised, whiteouts for deletes)
and appends it after the base layers. Packages or command without `image:`
fail the build. The base's diff_ids are checked against the runtime's copy. The
cache key covers the steps; `--json` gains an `exec` object. Limits: the layer
is owned by 0:0 (so setuid/setgid bits are stripped from entries the container did not
own as root, with a warning in the report and `exec.setid_stripped` in `--json`), package
versions are unpinned, and `--sandbox` with `packages:` or `command:` is refused
(it would otherwise drop them). Falsifiers
F1/F2 are in `tests/falsification_image_exec.rs` (`--features container-test`,
needs Docker; not run by CI). On a containerd-image-store daemon, `--load`ed
images do not resolve by tag (run by id). A base reference is refused unless it uses only
`[A-Za-z0-9._-/:@]` and is not `.` or `..`; an image with no `path:`, `packages:` or non-blank
`command:` fails validation as an image.

**Changed: `command:` on `type: image` is now a build step, not the entrypoint.** The new
`entrypoint: [..]` field sets the image entrypoint.

**`ResourceType` prints in its serde spelling in the CLI; the cron check guard skips only on a sudo refusal (PMAT-916, #433, #848, #445).**
About 50 CLI lines printed the Debug spelling (`WasmBundle`); they now print the snake_case spelling (`wasm_bundle`), and checks that compared the string with `"Service"`, `"Package"`, `"File"` or `"Mount"` compare with the new spelling. Lineage and provenance hash inputs keep the Debug spelling, pinned by golden tests. `cron` check probes the crontab read itself, so a crontab-only sudoers rule is observed; a missing sudo or a sudo refusal is a SKIP, and "no crontab" is `missing:`. `apply` refuses by name, leaving the crontab unchanged, when a forjar marker has lost its intact block, including a block whose entry line was deleted or commented out (the line after it is never taken for the entry).

**Encryption is now a default feature (PMAT-893, #893).** `cargo install forjar` includes
age: `forjar secrets keygen`, `secrets encrypt/decrypt` and state encryption work out of
the box instead of failing with "compiled without encryption support". `secrets keygen -o`
creates the identity file 0600 from the first syscall and refuses to overwrite.
`default-features = false` still drops age.

**BREAKING: `forjar secrets encrypt` no longer takes the secret as an argument; the `secrets` family never echoes one (PMAT-893, #895).**
The positional `VALUE` is removed: an argv secret is visible in `ps` and
`/proc/<pid>/cmdline`, and a value beginning with `-----BEGIN` (a PEM key) made clap print
the whole key twice in its "unexpected argument" error and tip. The plaintext now comes
from stdin (`forjar secrets encrypt -r R < key.pem`; `--stdin` is an
explicit form of the default, and conflicts with `--from-file`) or `--from-file PATH`. A positional value, or `-` as
an argv secret, is refused with a fixed message that does not contain it. Scripts that ran
`forjar secrets encrypt -r R VALUE` must pipe the plaintext on stdin.
Redaction scope: clap usage errors are replaced by a fixed message when the subcommand
word is `secrets`, a case-insensitive `secret*` word (glued secrets: `secrets=S`, `secretsS`,
`secret=S`) or `help`, and for an InvalidSubcommand error when a later word is a secrets
word (`--verbose S secrets encrypt`). Leading flags with glued values (`--verbose=S`) are
skipped when locating the subcommand word. `forjar apply -f secrets.yaml --bogus` keeps
clap's real error. A non-UTF-8 argument no longer panics or prints. Also changed in this family:
- a bad recipient reads `invalid recipient #N: not an age X25519 public key (value not shown)`
  (an unset shell variable can slide the secret into the `-r` slot);
- no path is echoed by `--from-file`, `keygen -o`, `decrypt -i`, `view -f`, `rekey` or
  `rotate` errors or success lines, only the io error kind (`NotFound`, ...);
- a failing stdout (full disk, closed pipe) is `cannot write to stdout` with exit 1, not a
  panic;
- stdin and `--from-file` plaintext is capped at 16 MiB (`plaintext exceeds the 16 MiB
  limit`, exit 1), so input size alone cannot reach an out-of-memory abort.
Known residual risk: forjar builds with `panic = "abort"` and does not disable core dumps or
zero plaintext buffers, so a SIGABRT or OOM kill while a secret is in memory can write it to
a core file. Run secrets commands under `ulimit -c 0`; `PR_SET_DUMPABLE`/`RLIMIT_CORE`
hardening and zeroizing are tracked as a follow-up (no safe wrapper is a direct dependency,
and `unsafe` is forbidden in this crate).

### Changed

- `forjar apply -t TAG` now runs the tagged resources together with their
  `depends_on` closure, as `-r` does, so a tagged deploy no longer executes
  against a prerequisite that carries no tag (PMAT-890).
- `forjar plan` against a state directory that does not exist is refused,
  naming `--state-dir`, instead of printing every resource as an add (#880).

**`check` and `apply --check` count an unreachable host as unmeasured, exit 4 (PMAT-659, #659).**
A host that never answered (ssh exit 255, or a transport error) was reported as `fail`, the same word
as drift, so a dead host read as "changes needed". It is now `unmeasured`: the text report prints
`UNMEASURED`, `--json` carries `"status": "unmeasured"`, `"unmeasured": N` and `all_passed: false`, and
the run exits 4 ahead of a drift verdict. Same rule as the drift detectors.

**`lock-prune -f` is scoped to the config it is given (PMAT-661, #661).**
It walked every machine directory under `--state-dir` and called every key the one config lacked
stale, so a state dir shared by two stacks lost the other stack's entries. It now touches only the
machines the config declares, and refuses, before writing anything, a machine another stack's stamp
also lists.

**drift with an empty state dir compares the declared pin live (PMAT-912, #852, #613, #694).**
`forjar drift` with an empty state dir (no lock for any machine) is now treated
as lockless: a declared pin is compared against the live binary, offline too,
instead of inspecting 0 resources and exiting 0. A state dir that holds another
stack's locks is not treated as empty, so a machine of this config that was never
applied there is not an error. The plan version-pin pass (`plan_version_pins::measure`)
is now covered by tests: a live version that is not the pin reads DRIFTED, the
skipped upstream leg is disclosed offline, and an undeclared machine reads NOT CHECKED.
For #694, which is already on main: a blank or whitespace-only package
`completion_check` now adds no assertion (it was a shell syntax error), and tests
pin that the check script includes both its presence checks and `completion_check`
for apt, cargo, uv and brew, and that `verify_against_host` asks that script.

**The disk-budget reaper deletes only what it can prove dead (GH-667, GH-669, GH-936; #667, #669, #936).**
The reaper loop runs one in-use check on every candidate of every reclaim kind,
before the idle check and before `rm`, so a `cargo_target` whose binary is
running is kept. The open-path scan reads `/proc/*/exe` and the file paths in
`/proc/*/maps` as well as `cwd` and `fd`. When the target cannot be reached even
by freeing every eligible candidate, the pass logs `UNREACHABLE` and the
shortfall, deletes nothing and still exits 1, instead of turning into a
time-to-live sweep. An empty or timed-out `/proc` scan is NOT MEASURED and
proves nothing dead; byte sums are exact above 2^31 and counted once across
overlapping rules.

Also merged since v1.34.0, one line each from the merge subjects:

- `apply --only-machine X` with `-m Y` (disjoint) is refused by name instead of converging nothing at rc=0 (#471, #950).
- `apply`: refresh-only selection, canary pre-hooks and a plan-file drift notice (#911, #941).
- `show` resolves `data:` sources before templates (#660, #934).
- `store import docker` removes the container it created (#621, #933).
- A timeout that fires before the child spawns still kills the child (infra#3590, #932).
- `lint` masks secret references so apply scripts are linted (#903).
- Dependencies: rusqlite 0.41 clears RUSTSEC-2026-0459 (#945).
- Tests only: the build test no longer depends on the host's docker or podman (#503, #948); a templated guard is pinned as seeded like a plain one (#590, #946).
- CI only: same-job `cargo test` steps run as one invocation (infra#3828, #978).
- CI only: 26 workflow jobs gain `timeout-minutes`, so a hung job frees its runner; `ci.yml` and `lint.yml` build without debug info or incremental state. No job is added, removed or skipped (PMAT-913, infra#3828, #972).
- Repository only: the dead `pmat_split.py` and `split_files.py` are deleted; no shipped code changes (PMAT-896, #958, #959).
- CI only: each weekly Stress Tests leg ran ten single-threaded `cargo test --lib` passes (6-9 minutes each) under a 30-minute timeout, so no leg could finish and fail-fast cancelled the others; legs now run three passes under 45 minutes with `fail-fast: false`, pinned by `tests/falsification_stress_workflow_fits_its_timeout.rs` (PMAT-673, #673, #914).
- Tests only: `tests/falsification_sec005_needs_a_token_boundary.rs` pins the bashrs 7.4.2 SEC005 token boundary: `disk-watch`, `ask-lane` and `desk-lamp` in quoted assignments are not flagged as API keys, which bashrs 6.68.0 did (#649, #914).
- Release workflow only: no Homebrew formula is published. Noah's ruling of 2026-11-13: "drop homebrew support". `release.yml` loses its `homebrew` job (red on the last five tags: `HOMEBREW_TAP_TOKEN` undefined since #462); `dist-artifacts` passes `--installer --binstall --nix --github-action --deb --rpm` instead of `--all`; `dist-forjar.yaml` drops its `homebrew:` block. `forjar dist --homebrew` is unchanged, and the external tap repo is untouched (PMAT-1014, #1016).
- `github_release` prints its missing-asset message under `pipefail` instead of aborting silently, and a curl failure is reported as a curl failure (PMAT-608, #910).
- The inode-pressure gate probes BSD/macOS with `df -i` and fails closed on output it cannot parse, so `apply` on a macOS host is no longer refused by the Linux-only probe (PMAT-995, #1003).
- `forjar --version` names the build commit (#639).
- A resource that fails is recorded as `action: failed` in the run log instead of being counted as converged (PMAT-688, #688).
- Fix: two concurrent applies can no longer both run. A racer could read an empty lock file, reap the live holder's lock and start a second apply; the lock is now published atomically with link(2) (FJ-LOCK-001 C1, #930).
- Fix: the apply lock is held from before validate until after the post-actions and is released on drop, so it no longer leaks on an early return or a panic (FJ-LOCK-001 C2, #930).
- `forjar drift` names the lock file(s) it read, or says none; `--json` gains `lock_files` (PMAT-585, #585).
- `plan -t` closes over `depends_on` like `apply -t`; `plan` gains `-p/--param KEY=VALUE`, and `plan --param ... --out` is refused (PMAT-890).
- CI only: git/bash-only jobs run on the `gate-light` runners (#1005); `softprops/action-gh-release` 3.0.2 to 3.0.4 (#904).

**State locks carry an owner id, are per machine, and can wait (FJ-LOCK-001 C1-C5, #923 #924 #925; merged as #930).**
The lock records uuid id, host, boot id, pid and starttime; release only removes a lock this process owns;
`--force-unlock <ID>` refuses a live local holder. Applies lock per machine plus a short global lock for shared
files, so a hung machine no longer blocks the others. `--lock-timeout` waits in FIFO order and the refusal names the holder.

## [1.34.0] - 2026-11-11

Version bump: v1.33.0 is already tagged, so this release carries everything
merged since. The entries below were listed under Unreleased.

**A service declared `state: stopped` is stopped when it is `activating` (PMAT-708, #708).**
The apply gated `systemctl stop` on `is-active`, which is false for a
`Restart=always` unit waiting to restart (`activating`, SubState `auto-restart`)
and for `deactivating`. The stop was skipped, the disable ran, the resource was
recorded converged, and the unit was running again ten seconds later. The check
asked the same question, so `--refresh` reported it unchanged. Apply and check
now read `ActiveState`: stopped means `inactive` or `failed`. Apply stops a unit
in any other state, leaves an inactive or unloaded one alone (a second apply is
a no-op), and fails if the unit is still not stopped after the stop.

**A multi-platform base resolves to the build target's manifest (PMAT-756, #756, IMG-001).**
When a base layout's top entry is an OCI image index (or docker manifest list),
`extract_base_layers` follows it to the `linux` manifest of the architecture it
builds for: `amd64` on an x86_64 host, `arm64` on an aarch64 host, else the
index's first entry. Tests name the architecture instead of reading the host, so
they hold on both chips.

**`drift` and `plan` compare a `github_release`'s live `--version` with its pin
and with the latest upstream release (PMAT-613, #613).** Both commands trusted
the lock and asked only whether the binary existed. paiml/infra pinned ollama to
`v0.33.2` on a box running `0.34.2`: `plan` said Create, `drift` said nothing,
and an apply would have downgraded it. The new detector works from the
declaration, so it also covers a pin missing from the lock. It reports DRIFT
when the live version is not the pin (and says the apply would DOWNGRADE), and
when the pin is behind the repo's latest release. Output with no version is
UNMEASURED, never clean. `--offline` skips the upstream check and says so. `plan`
adds a "Version pins" section and a `version_pins` JSON field, and changes no
plan action. The apply gate, the pull agent and MCP's unattended drift never act
on these findings, and `drift --auto-remediate` refuses when any exist.
And `apply` itself never downgrades: a `github_release` whose pin names a version
refuses, on the box and before the download, when the live binary is newer,
whichever path reached it (a lockless create, the drift gate, `--force`, the
pull agent). The message says to update the pin, or remove the binary to roll
back on purpose.

**`plan -r` and `apply -r` compute the same set, and a lockless create asks
its `completion_check` first (PMAT-615, #615).** Measured on paiml/infra's
lambda-labs with no lambda-labs lock: `plan -r ollama-model-qwen35-4b` said
`1 to add`; `apply -r` of the same id prompted `2 create`, because apply closes
its selection over `depends_on` and plan kept the exact id. The pulled-in
`ollama-binary` task runs `rm -rf /usr/local/lib/ollama` and restarts the
daemon, while its own check exited 0 on the box. `plan -r`/`-g` now close the
selection over `depends_on` as apply does, and the default apply path, its
confirmation prompt and `--dry-run` treat a resource with no lock entry whose
declared `completion_check` passes as unchanged. The apply records it
`converged` (with no `applied_at`: nothing ran), as the converge it replaces
did, so `drift` still inspects the guard; the previews write nothing. A check
that fails or cannot run still plans `create`.
Plain `forjar plan` keeps its actions lock-relative, but it does contact hosts: it asks each versioned `github_release` binary for its live `--version` (and, unless `--offline`, the latest upstream release) and prints the verdicts beside the plan.
`tests/falsification_lockless_check_before_create.rs` runs a real apply on
localhost; `src/cli/tests_plan_apply_same_set.rs` asserts the two sets are equal.

**`--exclude` is repeatable, understands `*` anywhere and `{a,b}`, and refuses a
pattern that matches nothing (PMAT-622, #622).** A second `--exclude` was refused by
clap, and `a*a` or `{a,b}-dir` were exact-match literals that matched nothing, so
the apply ran everything at exit 0. A typo did the same. `--exclude` now accumulates
(`ApplyScope` carries the list, so `apply`, `--check` and `--dry-run` read one list).
`simple_glob_match` backtracks on inner stars and expands nested, repeated brace
groups, which also widens `--subset`, `--resource-filter` and `extract`. Every exclude
pattern must match a resource in the config, or the run exits non-zero with
`--exclude 'p' matches no resource`.

**The disk-budget reaper no longer costs more than the disk it defends (PMAT-727, #727).**
One 15-minute pass on lambda-labs took 84 s of CPU: a `readlink` per /proc entry
and per fd, a `tr|head` per pid, and an unbounded `find` over the scan root.
The generated script now lists every cwd/fd link in ONE `find /proc/*/cwd
/proc/*/fd` pass, reads `comm` with the `read` builtin, and runs every walk
under `timeout` (`FORJAR_BUDGET_FIND_TIMEOUT`, default 120 s), `-xdev`, `nice` and
`ionice -c3`. A walk that times out, or a /proc scan that saw nothing, is NOT
MEASURED and fails safe: nothing is proven dead and nothing is deleted. The
default cadence stays `hourly`; a faster one (e.g. `*:0/15`) is an explicit
`budget_schedule`.

**A `copia` file transfer runs in the declared `sudo` context, so a source over
1 MiB no longer fails (#927, #940).**

Also merged since v1.33.0, one line each from the merge subjects:

- `plan --refresh` consults the host before diffing, writes nothing, and says what it could not measure (#415, #684).
- `plan --output-dir` honours `-r`/`-m`/`-g`/`-t` and never resolves a secret (#674, #675).
- `apply -r <one> --cost-limit` counts only the selected resources (PMAT-829, #833).
- A failing data source no longer fails the plan (PMAT-828, #830).
- A secret is redacted from the failure excerpt in lock, events and stderr (#782).
- `parse_config` reports the schema-free parse's error for a malformed document (PMAT-760, #786).
- `--resource-timeout` bounds the apply script on the wave path (#777, #778).
- `cron` with `state: absent` fails closed when the crontab cannot be read (#790).
- A new inode-pressure check and a `tmp_reaper` resource (#847, #849).
- `drift` names the resolved lock it read (#585, #957).
- The `package` cargo check tolerates a silent helper and runs binaries in a scratch directory (#662, #956).
- `is_local_addr` recognises addresses held by a local interface (#724).
- A sandbox's `$out` is sealed in-process (#410, #682).
- Dependencies: rusqlite 0.41 clears RUSTSEC-2026-0459 (#942); tokio 1.54.1 (#783); zip 9 (#715); webpki and rustls bumps (#711).
- CI and release engineering: ARM64 clean-room gate jobs (#827), PR-number concurrency groups (#976), mutation runs on schedule only (#973), the quorum-receipt gate reads the receipt store (#874).

## [1.33.0] - 2026-09-28

Promotes 1.33.0-rc.1 (below) unchanged, plus one release-pipeline fix.

**An aarch64 Linux release leg can run the `cross` it installs (#611).**
`build-binaries` uses a private `CARGO_HOME`, so on a runner without `cross`
the step installed it into `$CARGO_HOME/bin`, off PATH, and the build died with
`cross: command not found`. `checksums` and `publish-release` then skipped and
the release stayed a draft with no assets (v1.32.0; v1.33.0-rc.1 twice). The
step now adds `$CARGO_HOME/bin` to `$GITHUB_PATH`.

## [1.33.0-rc.1] - 2026-09-28

**A mount's ownership options are checked state (PMAT-642, #642).** The mount
check compared only the `findmnt` SOURCE, so the right share mounted with the
wrong `uid`/`gid`/`file_mode`/`dir_mode`/`mode` reported converged and apply
never remounted it. The check now compares every declared ownership key with
the live OPTIONS (a key the kernel omits as its default), and apply remounts on
drift with a plain `umount` that refuses a busy path instead of detaching it
lazily.

**An `x-systemd.automount` remount no longer stacks a stale mount, and a stack
is drift (PMAT-648, #648).** The #642 remount ran its own `mount -t`; touching
the trigger fired systemd's automount from a unit that still held the old
options, and forjar's mount landed on top while the check read the top mount
only. The check now counts every non-autofs filesystem at the target. For an
automount entry, apply writes fstab, runs `systemctl daemon-reload` before
detaching, detaches the whole stack, and lets systemd mount on a path touch. A
busy stack fails loudly on every path. Plain mounts are unchanged.
`tests/falsification_648_automount_stack.rs` models the kernel stack and the
unit.

**`query_latency_under_50ms` asserts the best of 5 samples (#647).** One cold
sample under load turned it red and blocked the rc clean-room.

**A `state: file` check asks for the declared content and mode, not just
existence (PMAT-600, #600).** `check_script` was `test -f`, and `apply
--refresh` re-applies only what its check fails, so a file holding the wrong
bytes was certified converged. With no lock entry it was seeded as converged;
with a lock entry, one run printed `drift: … pv.pin content changed` and then
`0 converged`, which left a fleet pin at `0.65.2` under a declaration of
`0.68.2`. The check now asserts existence, the sha256 of the declared bytes
(`sha256sum`, else macOS `shasum -a 256`; no hash tool fails closed), an octal
`mode`, and `owner`/`group` where declared, each with its own marker
(`stale:content`, `stale:mode`, …). A file that already matches is not
rewritten. `tests/falsification_refresh_writes_a_stale_file.rs` covers both
doors, mode drift and that negative control.

## [1.32.0] - 2026-09-20

**The per-machine lock names the binary that wrote it, on every write
(PMAT-565, #565; paiml/infra#605 third signature).** Measured across four
fleet locks under one 1.30.0 binary: `generator: forjar 1.1.1` and `forjar
1.13.1` on two files rewritten in the same minute, `generated_at` current on
both — the field was stamped once when the lock was created and never touched
again, so the pair was a claim no version of forjar could have made. Now
`state::save_lock` stamps `generator` with the writing binary (exactly what
`forjar --version` prints) on every write, and moves the value it replaces
into a new `created_by` the first time, so the creator is named rather than
erased and a lock written before 1.31.0 still parses. Every path that writes
a `StateLock` goes through it: two review lanes found `lock-repair` and
`lock-migrate` writing with a bare `fs::write` — unstamped, and with a stale
`.b3` sidecar that the next apply refused on — and both go through the writer
now; `lock-restore` and `lock-tag` copy bytes rather than write a lock, and
are named as such in the contract. `forjar lock --restamp --state-dir <dir>`
rewrites every `<machine>/state.lock.yaml` directly under a state dir through
the same writer in one run, sidecars included — `--dry-run` lists, `--json`
reports, a second run changes nothing — so a fleet converges in one command
rather than on the next incidental apply. It does not descend into
`--workspace` subdirectories (run it once per workspace dir), does not touch
`forjar.lock.yaml` (the global lock, which `apply` already restamps), and
skips encrypted `.yaml.age` locks. Contract `contracts/lock-names-its-writer-v1.yaml`; six
cases through the writer and the binary — five RED before the stamp existed,
the sixth (`lock-repair`) added when the review found the bypass.

## [1.31.0] - 2026-09-16

**`forjar drift` declines — exit 2, the count named — when it inspected none
of the resources it was asked about, and never grades a resource from a
manifest it was not given (PMAT-564, #564; paiml/infra#605 first
signature).** Measured on yoga under 1.30.0: `drift -f forjar-ephemeral.yaml`
inspected 0 of the 10 resources that manifest declares, graded two files from
`forjar.yaml` — a manifest the run was not given, in the very category its own
census line called skipped — printed `Drift detected: 2 resource(s)` and
exited 0. The file detector walked the lock and never asked whether the
config declared the entry; the non-file detector always had. Now a locked
resource the config does not declare is skipped as `in the lock, not in the
config` by every detector, and a run whose declared resources were inspected
0 of N exits 2 with `declined: inspected 0 of N declared; no lock holds them`
(or the skip reasons, e.g. `--no-task-checks`). N is the config's count, never
the lock's. One inspected resource is enough to be graded rather than
declined; an unmeasured resource — asked and unanswered — outranks a decline
and keeps forjar#549's exit 4; `--json` declines with the same code; a bare
`drift` with no `-f` still grades every lock entry. Contract
`contracts/drift-declines-on-empty-scope-v1.yaml`; the suite runs the binary
and was RED 5/6 on the unfixed source.

**A `service` is converged only while the loaded unit executes the declared
program (PMAT-560, #560).** Measured on yoga, 2026-09-15: `github-runner-
ephemeral.service` was declared with a unit file whose `ExecStart` named
`run-ephemeral-docker.sh`, the unit systemd had loaded executed
`run-ephemeral-docker-v3.sh` — root-owned, five days old, a hand iteration the
repository never saw — and every check reported the service converged. The
resource asked the host `is-active` and `is-enabled`, and both were true of a
unit running unreviewed code. Two optional fields close the gap: `exec_start`
is the path systemd must report as the loaded unit's `ExecStart` program (read
with `systemctl show`, so a drop-in or an edited file is seen for what it is),
and `exec_sha256` is the sha256 of the file at the LIVE path — never of the
declared one, which would confirm the file forjar wrote and prove nothing
about the unit. `check` exits non-zero with a marker naming what actually
runs, `apply` fails the resource rather than reporting a started-and-enabled
unit converged, and the state query carries the live path and digest so
`drift` sees a program swapped after apply. An unloaded unit is a divergence.
A service declaring neither field emits exactly what it always did and its
observed digest does not move. `validate` refuses a relative `exec_start` or a
digest that is not 64 lowercase hex (a `{{…}}` template in either is left to
the resolver), since the host compares both as strings.
Contract `contracts/forjar-unit-exec-parity-v1.yaml`; the falsification suite
executes the emitted shell against a fake host whose `systemctl` prints the
line systemd 249 prints, and was RED 8/10 on 1.30.0.

**`forjar drift` exits 1 on any DRIFTED line, on every run, with no flag
(PMAT-562, #562; paiml/infra#605 second signature).** Measured on yoga and
gx10 under 1.30.0: `Drift detected: 2 resource(s)` followed by `rc=0`. The
verdict reached the exit code only with `--tripwire`, which was documented —
and that is what made it a design defect: the default was fail-open and the
caller had to know to ask for the exit code that means what the output says,
the forjar#352 class. The flag is still accepted and changes nothing: same
verdict, same output, same exit, with or without it. `--json` exits 1 too; a
finding `--auto-remediate` repaired was still a finding; a run that could not
measure a resource and found no drift still exits 4 (forjar#549). The book's
exit-code tables said 2 in one place and 10 in another for a verdict that
has exited 1 since #549; they now say 1, and `ErrorClass::Drift` (10) is
recorded as reserved and unemitted. Contract
`contracts/drift-verdict-exit-v1.yaml`; the suite runs the binary and was RED
4/5 on 1.30.0.

### Upgrade note — `exec_start` / `exec_sha256` are new `Resource` fields, so every hash moves once (#560)

Since #403 the desired-state hash covers every serialised field of
`Resource`, so adding the two exec-parity fields moves every recorded lock
hash: the first `forjar apply` after upgrading replans every resource as
`Update` once, and every `state: absent` resource as `Destroy` once. This is
the same one-time re-converge #403 documents for any new field and #406 did
for `sensitive:`. Run `forjar plan` first and read it; then one `forjar
apply`; the second plan is clean. `forjar reseal` is NOT the migration.

## [1.30.0] - 2026-09-13

The third cut under the two-day cadence (PMAT-225; due 2026-09-13T19:55:10Z).
Nine PRs. One changes what forjar SAYS about a machine it could not reach; the
other eight are the gates and records that decide when a cut may happen at all,
and most of them were found by RUNNING the 1.29.0 machinery rather than by
reading it — including one in which `/releases/latest` had been serving a
four-version-old binary for days while gate R called the release fine.


**`forjar drift` reported a host it could not reach as drifted (PMAT-549, #549).**
Every detector read a query the target never answered as the target's answer.
Over SSH, `ssh` exits 255 when it cannot connect, and the transport hands that
back as a finished command, so the file detector printed `MISSING`, the word a
reached host earns for a file that is really gone. Measured on 1.29.0 against
203.0.113.9 (TEST-NET-3): `drift_count 1`, `actual_hash MISSING`, detail
`… not accessible: ssh: connect to host 203.0.113.9 port 22: Connection timed
out`. A timeout became `ERROR`, and a task whose `completion_check` never ran
became `completion_check: FAIL`. A directory whose second query, its `ls -la`
listing, failed or never came back was reported clean.

A transport error, or exit 255 from an SSH transport, is now `UNMEASURED`. One
reader, `tripwire::drift::unmeasured`, decides it for every query the file,
task, image and state-query detectors make, so they cannot disagree. The
census gives it its own count, never inspected and never skipped, so
`in_scope` is `inspected + skipped + unmeasured`. `--json` lists it under
`unmeasured` rather than `findings`, adds `unmeasured_count` and
`resources_unmeasured`, and keeps `drift_count` equal to the length of
`findings`. Text output never prints `No drift detected.` while anything went
unmeasured. `--tripwire` exits 4, the connection class, when nothing drifted
and something went unmeasured; real drift still sets the exit code.
`--alert-cmd`, `policy.notify.on_drift` and `--auto-remediate` still act on
drift only, so an unreachable host no longer triggers them. The MCP `drift`
verb splits the same way and names each unmeasured resource in `unchecked`. A
directory listing the host refused is now an `ERROR` finding.

A remote script that itself exits 255 over SSH is also read as unmeasured,
which errs toward "not known", never toward clean. `apply` still treats an
unmeasured resource as observed drift and plans to reconcile it, as it did the
old `MISSING` finding; the line it prints now says `not measured` where it said
`not accessible`.

*Upgrading a `--json` consumer:* an unmeasured resource is no longer in
`findings`. A consumer that judges only `findings` and runs drift without
`--tripwire` will read an unreachable host as clean, so judge `unmeasured` as
well. paiml/infra#560 is one, measured: exit 0 and `no unexcused drift` over a
host nothing answers.


**The latest release is the latest release (PMAT-534, #534).** Measured
2026-09-12: `repos/paiml/forjar/releases/latest` resolved to v1.25.2 while
v1.26.0, v1.27.0 and v1.28.0 were all `prerelease=false draft=false` and days
newer. Every `curl -L .../releases/latest/download/…`, every badge and every
script following that URL got a four-version-old binary, for days, while gate
R reported the release fine. A release is BORN a prerelease (PMAT-166) so no
consumer sees a half-uploaded one; nothing was checking that it stopped being
one.

**A PR and its commits name one ticket (PMAT-540, #540).** PMAT-535 closed the
BRANCH half at push time, where the pull request does not yet exist and its
title is typed afterwards — so `fix/ci-lint` with a PR titled `(PMAT-520)`
reproduced #532's misattribution untouched. Gate A holds the PR object, the
merge commit and the receipt, so it compares the id the PR is filed under
against what the merge actually claims.

**CI selects the dogfood gate the change can move (PMAT-542, #542).** The
PMAT-237 classifier decides WHETHER the heavy jobs run and works — 3 of the
last 25 merged PRs were `code=false` and skipped everything — but one boolean
covered all of them, so a change to `scripts/` or `tests/` also paid for a
release build and two gates that read a surface it cannot reach.

**A branch names the ticket its work claims (PMAT-535, #535).** The branch name
is load-bearing for three gates and nothing checked it: gate A resolves the
receipt path from it, gate E the quorum slug, gate T the release WINDOW.
Measured on #532, pushed from `PMAT-520-book-v1.29.0` while every commit
trailer, the title and the receipt said PMAT-531: every window arm credited
PMAT-520 — already SHIPPED in 1.29.0 — to v1.30.0, and PMAT-531 was invisible
to all of them.

**The SIGPIPE class is closed, and the rule covers the tree (PMAT-240, #530).**
A pipeline whose right-hand side can exit first — `grep -q`, `grep -m`,
`head`, `jq -e` — makes the left side take SIGPIPE, and under `set -o pipefail`
that is 141: gate T reported UNMEASURED on about one run in three. PMAT-239
had fixed three instances and written a rule covering THREE FILES; its own
census found eighteen more sites and thirteen were still present.

**Gate T reads the cookbook's LOCK, not its requirement (PMAT-537, #537).**
What `cargo` builds in the cookbook is what `Cargo.lock` pins, so a
requirement that merely ADMITS the release is not evidence the release was
what got built.

**The 1.29.0 release record (PMAT-533, #533).** forjar 1.29.0 on crates.io,
docs.rs built, 14 release assets, `/releases/latest` resolving to it, and
`make dogfood-published VERSION=1.29.0` exiting 0 — the surface and the 18
documented invocations measured against what crates.io serves, including 98
cookbook configs. Five false sentences were caught before the record became
the record.

**Book v1.29.0, and the first cookbook commit any release has named
(PMAT-531, #531).** `release-goal.sh cut v1.29.0 --next v1.30.0`: thirteen
PRs, sixteen tickets, the dogfood and crux documents, and `7c100454` — the
paiml/forjar-cookbook commit the release was qualified against. Every release
before this one claimed to have been dogfooded against a cookbook nobody
named.

## [1.29.0] - 2026-09-11

The second cut under the two-day cadence (PMAT-225; due 2026-09-12T16:07:14Z).
Twelve PRs across fifteen tickets, every one labelled `release:v1.29.0` at the
moment it merged rather than at the cut — this cut's own PR is the thirteenth
and is not counted, because it has not merged. All of it is the release machinery
itself, and almost all of it was found by RUNNING that machinery rather than by
reading it: shipping 1.28.0 exposed three defects the same day, gate T's own
first green run exposed a fourth, a pmat upgrade turned a release gate red
overnight, and five rounds of review lanes exposed thirteen more that no gate
would have caught — including one round in which every claim put to it fell.

**Every tagged release names the cookbook it was qualified against, and the
gate asks whether that cookbook can use it (PMAT-241).** paiml/forjar-cookbook
is where forjar is USED rather than described: gate D validates its configs
against the built artifact on every dogfood run, and `make dogfood-published
VERSION=x.y.z` does it against what crates.io serves. Nothing recorded WHICH
cookbook that was. Measured: the cookbook's master is `7c100454`, dated
2026-08-29, and TEN `v*` tags went out after it. From `cookbook_floor`
(v1.29.0) every ledger row names the cookbook commit the release was qualified
against — `release-goal.sh window` takes it from `git ls-remote` at the moment
of the cut, so `cut` books it — and gate T refuses a row that names none, names
a branch instead of a commit, names a commit the cookbook does not carry, or
names one whose `Cargo.toml` cannot admit the version that shipped. The
admission test is CARGO's, not `>=`: `forjar = "1.2"` is `>=1.2.0, <2.0.0`, and
a plain `>=` passes 2.0.0 against it — a false green at exactly the release
this arm exists to catch. Caret, tilde and exact each get their own ceiling,
and a version this rule cannot evaluate is refused by name rather than measured
wrong. If the cookbook cannot use the release, the cookbook is bumped as part
of the cut.

**A shipped ticket says it shipped (PMAT-236).** Gate T reconciled the ledger
and the `release:<tag>` labels and neither looked at `status`, so on the day
1.28.0 shipped the roadmap said none of its work had started: sixteen tickets
across five releases read `planned` or `inprogress` while their labels were
correct, and no gate went red. The new arm checks every ticket a tagged row
names and every ticket merged since the newest tag, and it fired on PMAT-232
the moment it existed — the drift recurring within a day of the backfill
(PMAT-235).

**Gate R's verdict says what is pending, and why (PMAT-234).** After every
successful release gate R printed `PASS pre-tag … PENDING until the tag is cut`
about a version that was tagged, published, on crates.io and rendered on
docs.rs, because one flat `pending` string could not tell "the tag does not
exist" from "no cut is in flight". The notes are two sets now, either verdict
reports the other as `also pending`, and the one remaining note reports whether
the crux document exists as a MEASUREMENT rather than asserting it is missing —
which it was doing while the file sat there at 13KB.

**A PR runs what its change can break; the release still runs everything
(PMAT-237).** One PR cost about 131 job-minutes on a fleet of twenty runners
shared with every other paiml repository, and eight of the ten most recently
merged PRs touched no `src/` at all. `scripts/ci/changed-class.sh` is an
ALLOW-LIST of the harmless — an unclassified path, an unreadable diff and an
empty list are all code — and the heavy jobs are gated on it. `ci / gate` and
the proofs aggregator refuse a skip when the class says code and refuse an
unmeasured class, and `--no-renames` keeps a rename out of `src/` visible as a
deletion. Coverage is deliberately NOT gated: the 95% line floor is a property
of the repository, not of one diff. The honest saving is three PRs in ten
skipping seven jobs, 70% of the minutes for each.

**The release workflow stops assuming it owns `/tmp` (PMAT-230).** Both
`gh release download` calls now pass `--clobber` and the two other fixed `/tmp`
paths are cleared before use. On a non-ephemeral self-hosted runner the
previous release's files were still there, and the download failed rather than
overwriting them — measured by a release that could not finish.

**`publish-release` publishes a draft whoever created it (PMAT-232).** The step
read the release state and un-drafted only a release it had created itself, so
a release created by another job stayed invisible to everyone but its author.
It now reads the state, publishes, and asserts `draft=false` unconditionally
with an error rather than a warning.

**The status line renders what it can, and a census note is a diagnostic
(PMAT-228, PMAT-229).** A note about the ticket census was written to stdout
and parsed as data; it goes to stderr. And when the merged count cannot be
measured, the status line renders the goal with `merged=UNMEASURED` and exits
2 rather than printing nothing — an unmeasured number is its own answer.

**Three pipelines could take SIGPIPE and call a readable registry UNMEASURED
(PMAT-239).** `printf | grep -q` and `git tag | head -1` under `set -o
pipefail` return 141, and gate T reported `grep exited 141 … UNMEASURED` on
about one run in three. The three in the release-goal scripts are one process
each now, a rule refuses the pattern in the files this work owns, and a census
of eighteen further sites elsewhere is committed as PMAT-240.

**The verdict line counts tickets and PRs separately (PMAT-238).** It said
"8 of 7 PR(s)" because one PR carried two tickets.

**Gate B records what pmat 3.40's six new checks measure, and refuses growth
(PMAT-521).** Gate B was green when 1.28.0 was cut and red on main the next
day: pmat 3.40 put six checks in the comply roster this repository has never
satisfied. What each reports, as a FINDING COUNT and not a ceiling: CB-2110,
49 specifications with no front-matter; CB-2111, the same 49 unjudgeable
because of it; CB-2112, 34 (24 items with no GitHub issue, 10 whose id does not
match their issue); CB-2114, 34 with no release binding; CB-2115, 43
disagreements between the roadmap and GitHub. Not one is a regression from any ticket in this window. The
doctrine forbids a skip, so `scripts/ratchets/cb21xx-baseline.json` records a
ceiling per check with the instrument that produced it, Arm 1 exempts exactly
those five ids and Arm 7 enforces the ceilings from the same comply run Arm 1
made. A check exempt but not ratcheted, a check that has left the roster, a
second entry under one id and a count the message does not carry are each
UNMEASURED and red BY NAME. **The convention that stops it being a treadmill
was measured, not assumed**: from here a ticket's GitHub issue is created first
and the roadmap id's tail IS the issue number, the issue goes on the release
milestone, and `release:` is the bare version string. Two tickets were minted
for this release under those rules and no count grew; one fell.

**A ratchet measurement cannot eat the machine (PMAT-522).** The script that
measures a comply check runs `pmat comply check`, and `pmat comply check` runs
every measurement command declared in `.pmat-ratchet.toml`. Declaring one is a
cycle by construction, and doing so took a 48-core machine from idle to **9,740
processes and a load average of 3,026** in minutes. Three things close it: a
sentinel that refuses the re-entry with exit 3 and prints NO count, because a
`0` there is read as the check reporting no findings; a process cap measured in
THREADS, because `ulimit -u` is per-user and counts threads — a fixed cap and a
process-derived one each killed the script's own fork on a host at 226
processes and 2,352 threads — which FAILS CLOSED when it cannot be established;
and a test refusing any committed ratchet config that names the script.

**The 1.28.0 release record (PMAT-231, PMAT-227, PMAT-235).** The ledger row
booked from the tag, the open goal moved to v1.29.0, the sixteen drifted
statuses backfilled, and the three defects shipping 1.28.0 exposed written
down rather than remembered.

## [1.28.0] - 2026-09-10

The first cut under the two-day cadence `docs/roadmaps/releases.yaml` declares
(PMAT-225; due 2026-09-10T22:10:01Z). Nine PRs merged since 1.27.0 across nine
tickets, every one carrying `release:v1.28.0` before the cut, all of it found by
an operator or a review: three more fleet defects (#485's write side, #487's
second half, #495), three planner and cache defects the reviews of those
located (#497, #499, #501), two gate shapes (#491, and the release goals of
#506), and this cut's own one-line change to the quorum gate's rail. Test-only
and not a behaviour: the `forjar-contracts` corpus test is gated on the corpus
rather than on a sibling checkout (#452, PR #494).

**Every ticket names the tag that shipped it, a PR is tagged when it merges,
and the two-day release cadence is a gate (#506).** Nothing in the tree, on
the roadmap or on the issues named the release a merged ticket would ship in;
the only ticket-to-tag link was the squash-commit subject, which is lossy (the
1.27.0 release commit names `PMAT-212/213/214` and a `PMAT-[0-9]+` scan sees
one of three); and no gate asked whether the newest tag was old.
`docs/roadmaps/releases.yaml` now declares the release goals in the
`paiml-implement` goal shape — `cadence_days`, the floors, one row per tag
(cut, PRs, tickets, dogfood receipt, crux document) and the open goal
(`next.tag`, `next.due`) — every roadmap row a tag's window names carries the
label `release:<tag>` and every ticket merged since the newest tag carries
`release:<next.tag>`, and gate T (`scripts/dogfood/tagged.sh`, in
`make dogfood-release`) re-derives every row from git and GitHub and is red
by name wherever the declared and the measured disagree, where a merged
ticket is unlabelled, where a receipt is missing at HEAD, and where the cut is
overdue with the version unbumped. `make release-goal` prints the join as one
status line with `basis=` on every number; `scripts/release-goal.sh
sync|tag|alias|cut` are the textual pens. Beside it, gate A resolves a PR's
first ticket id against the roadmap: an id that is no row is named and red
unless a row declares it as `alias:<id>` (PR #496's branch was named after a
ticket that never existed), never skipped for the next id.

**The committed-quorum gate has a shape a `kind: triage` branch can satisfy
(#491).** A triage branch classifies and links — a ledger under `docs/audits/`,
roadmap rows, its own receipt — and writes no code, so it had no Rust test to
name and no citable path: it anchored 0% of its claims by construction and
could not satisfy the falsification block, and every triage PR was pushed
`waived`. A receipt may now declare `kind: triage`; the gate then verifies from
the diff that the branch touched nothing outside `docs/audits/**`,
`docs/roadmaps/roadmap.yaml` and `.quorum/**` (a triage receipt over a code
diff is refused by name), requires the falsification block to say
`not_applicable` with a reason and refuses one that also names a test, prints
exactly what it did not verify, and lets a citation into documentation the
branch touches anchor a claim — for that kind only, so a code branch cannot
anchor its claims on the receipt it wrote itself. Every other floor is
unchanged. The other half of the rail lives in the `paiml-implement` skill
(paiml/paiml-implement#68).

**An I/O hash is recorded and read only for a machine this host answers for,
and the `cache: true` reader asks the planner's question (#501).** The apply
path hashed the controller's tree into every machine's lock, and the executor's
input cache read it back for a `cache: true` task on any machine — a hash of
files that were never on that machine. Beside it the reader hashed the state
directory's parent while the writer hashed `working_dir`, and the hash folds
the expanded path in, so the cache never hit: every `cache: true` task re-ran
on every apply. Now the writer records nothing for a machine this host does not
answer for (an absent hash reads as re-run once, never as clean); the reader
refuses to answer for such a machine, hashes the writer's base, and asks
exactly what the planner asks — inputs unchanged AND outputs present and
unmodified — so a deleted artifact is rebuilt; `--force` bypasses the cache;
and a hit settles the row's spec hash, so the next plan reads `0 to change`
rather than `1 to change` forever. Found by the #499 review. The behaviour
this makes visible: a `cache: true` task whose command changed but whose
declared inputs did not is now skipped, the make semantics the cache always
declared; `--force` runs it.

**A build-I/O probe answers only for the tree it was taken on (#499).** The
probe map was keyed by resource id alone, so a task declared on a local and a
remote machine planned the remote row from the controller's probe: local
inputs stale, remote row `Update` from a hash of the wrong tree; local inputs
fresh, remote row `NoOp` with the remote tree unmeasured. The map is now keyed
by (machine, resource): a digest answers for the machine it was taken on and
no other, the remote row keeps config-hash planning and is named in the plan's
`unprobed` census. Found by the #497 review. `api::probe_all` returns the new
`api::ProbeMap`; the supported surface grows from 11 to 12 items.

**The plan names what it did not probe (#497).** A missing build-I/O probe
and a probe that found nothing stale both planned `NoOp`, and the probe is only
taken for machines this host answers for, so a converged task on any SSH target
planned `NoOp` over changed sources and said nothing. The action is deliberately
unchanged — rebuilding every unprobed resource would rebuild every remote task
on every apply and break f(f(x)) = f(x) at the plan level — and the plan now
carries `unprobed`, a census of the (resource, machine) rows it did not measure,
each with its reason, rendered on every surface: the TTY plan's disclosure
prose, `plan --json` and the MCP/HTTP `PlanOutput` (`unprobed`, always
present), `apply --dry-run`, and the sealed plan file, which still verifies
byte-identically when the census is empty. `probe_covers` is the one definition
of what a probe covers.

**A file resource on a remote machine records that machine's baseline, not
the controller's (#485).** The lock-baseline writer hashed the controller's
file at the declared path for every transport but a container, so a resource
declaring `/home/<user>/.bashrc` on an SSH machine recorded the workstation's
copy; drift then read the real file from the machine and compared it against a
third one, and the gap never closed. One predicate,
`transport::controller_answers_for`, now decides for apply and drift alike
whether this host answers for a machine, and a remote baseline is read through
the transport by the same reader drift uses, so a file whose whole content is
the directory marker is digested the same way on both sides. Existing lock
entries keep their wrong hash until the next apply on that machine.

**`drift` measures a guard the lock believes is broken (#487).** A `type: task`
resource whose apply had failed was skipped by drift as "not converged in the
lock" — precisely the resource whose live state is most worth measuring. A
`completion_check` is an assertion, not a baseline: it needs nothing from the
lock to be answerable. drift now runs it; a failing assertion is a DRIFTED row,
`--tripwire` exits 1 on it, and a failed task with no `completion_check` is
named as unmeasured rather than silently skipped. File, image and the
state-query path are unchanged by design, and a test fails if that stops being
true.

**A pepita namespace is not the controller at the three sites that read one
(#495).** `machine_is_local` excluded a container and not a namespace, while
the predicate drift and the lock writer share excluded both, so the build-I/O
probe, the pre-plan probe and output verification hashed and stat'ed the
controller's tree for a namespaced machine whose rootfs is its own — declared
artifacts were reported missing because they were looked for here. All three
sites now ask the shared predicate, and a rule over all of `src/` keeps a
fourth site from reappearing.

**The committed-quorum gate's triage rail admits the release ledger
(PMAT-226).** `docs/roadmaps/releases.yaml` is a declared-side file the way the
roadmap is — one row per tag, edited textually — and booking a tag's row after
the cut is classify-and-link work with no code in it. The rail from #491 named
`docs/audits/**`, `docs/roadmaps/roadmap.yaml` and `.quorum/**` only, so a
`kind: triage` receipt over the booking was refused by name and a `kind: code`
one could anchor no citation: the one PR every release needs had no honest
shape. The rail now names the ledger beside the roadmap, by file and not by
directory; every other path outside the rail is still refused by name.

## [1.27.0] - 2026-09-08

Four defects found by the operator running forjar against the fleet, all filed
on 2026-09-08, all fixed here. Three of them are the same shape: forjar answered
a question that was not asked, and the answer looked like a fact about the
machine in front of you.

**`drift -f <config>` answered about machines that config never declares
(#488, #485).** The state-dir walk ignored the config entirely: measured, 31
stacks checked from a config declaring one machine, the first row reported
belonging to a different box. Worse, `check_machine_drift` resolves a stack with
`config.machines.get(name)`, so a stack the loaded config does NOT declare
missed, fell to the lock-only arm, and was compared against the LOCAL
filesystem. A resource living on another machine was judged by the path of the
same name on the workstation. That is why a file whose content was byte
identical to its declaration reported DRIFTED with two stable, different hashes:
they are hashes of two different files on two different computers. `apply`
converged the remote one, the next `drift` re-read the local one, for ever. The
walk is now scoped to the machines the config declares; `--all-stacks` asks the
wide question on purpose; every DRIFTED row names its machine, so even an
aggregated run can be attributed. A `-m` naming a machine the config does not
declare is refused by name rather than scanning nothing and reporting clean.

**A task whose command exits non-zero latched, and `--refresh` could not free
it (#487).** The generated script is command-then-check, so once the lock
recorded a failure every later apply re-ran a command that cannot succeed and
never reached the check. `--refresh` is documented as "re-run check scripts,
only re-apply what fails" and did not re-check an entry already recorded as
failed. It does now — and it writes down what it measured, so one `--refresh` is
a way back rather than a flag to pass for ever. Only promotions are persisted,
on the evidence of a check that ran on the host and exited 0.

**The cargo provider's check could not see what its install had just written
(#489).** The install action repairs its own PATH; `package_check` and the drift
observable did not. On a host where cargo is not on the NON-INTERACTIVE PATH —
which forjar creates itself by running `rustup-init --no-modify-path` — forjar
installed a crate successfully and then reported it `missing:` for ever, and
re-ran the rustup bootstrap on every apply because its own guard kept missing.
All three sites now emit one shared, idempotent prelude that honours
`CARGO_HOME`. No shell file is touched.


## [1.26.0] - 2026-09-08


**A file resource whose PATH contained `666` or `777` could not be applied
(PMAT-204).** forjar emits `chmod '<mode>' '<path>'` for every file resource
carrying a `mode:`, and the I8 gate refused it: bashrs SEC017 scans the literal
text of any line containing the word `chmod` for `777`/`666` and never asks
which word is the mode, so `/opt/app666/config` read as a world-writable chmod
and the resource failed. The same rule missed the real case — measured
2026-09-07 against the pinned bashrs 6.68.0, `chmod '0666' '/tmp/plain/t'`
produces no finding at all, because the boundary check cannot see `666` behind
the leading `0`. The gate no longer lets the path
speak for the mode, and it does not try to parse shell itself: it redacts quoted
PATH LITERALS only — a `/` in them, no whitespace, no backslash, no shell
metacharacter, no `chmod` — asks
bashrs again, and drops the SEC017 finding only if the rule stops reporting on
the redacted line. A second chmod
anywhere on the line — behind `sudo`, inside backticks, after `env`, in a
subshell, in an `&&` list, or behind a backslash-escaped quote — survives
redaction untouched and is still refused; the first attempt at this fix looked
for the chmod command itself and accepted all of those shapes, and the second
mis-paired escaped quotes, both caught by review lanes and a direct re-run
against the pre-fix baseline before either shipped. In the other direction forjar now judges what bashrs cannot:
every world-writable mode on any line, in any width (`0666`, `00666`, `0662`),
symbolic in any clause that ends up granting it (`a+w`, `o+w`, `u=rwx,o=w`, but
not `o=r-w`, which takes it away again) or sitting inside a subshell, backticks
or `find -exec`, is refused under
forjar's own code `FJ-CHMOD-WW`, naming the mode. Two shapes remain undecidable
by either instrument and are refused by neither, exactly as before: a mode held
in a variable, and `--reference=FILE`, which takes the mode from another file.
`forjar validate --check-security` still reports an insecure mode as a warning
on a config that loads — the refusal is at the point of execution, so scanning
an insecure config remains possible.

**`apply`'s resource-set selectors resolved independently, one bug per
selector (#466, #467, #468).** Measured 2026-09-05 against `paiml/infra`:
`apply --dry-run -r stack-tool-forjar` printed all 139 resources of a fleet
manifest as "would execute" although the executor and the confirmation prompt
scoped to one (#466); `apply --check --subset screen-sharing` ran all 32
resources of a manifest and exited 1 on four drifts outside the subset because
`dispatch_apply_b.rs` returned into `cmd_check` before the scope filters ran,
and `--check` had no parameter for `--subset`/`--exclude`/`-g`/`--skip`/the
machine selectors at all (#467); `apply --subset stack-tool-forjar` was
refused with `depends on unknown 'rustup-installer'` although the file
declares it and the lock has it converged, because `filter_subset` pruned
`config.resources` before `resolver::build_execution_order` validated the
edges (#468).

Every resource-set selector `-r`, `-g`, `--subset`, `--resource-filter` and
`make` goals now resolves exactly once, in one order that is the fix:
**parse -> validate the full graph -> filter by graph closure -> validate the selection -> check | dry-run | apply.**
The full graph is validated first, so a declared `depends_on` is never
"unknown"; the positive selection is then closed downward over `depends_on`
(the way `apply_goal_closure` already did for `make` goals), so a targeted
apply cannot run against an unconverged prerequisite it never selected;
`--exclude`/`--skip`/`--only-machine`/`--exclude-machine` narrow that closure
by *contracting* the edges to what they remove rather than deleting them, so a
dependent whose prerequisite was explicitly excluded keeps running instead of
failing on a dangling edge; the narrowed selection is validated again before
any SSH socket or gate runs. `-m` stays the executor-level machine filter it
was (a closure must not pull a dependency across machines) and `-t` the
plan-level tag filter. `--check`, `--dry-run` and the real apply all
consume that one resolved selection — none of them re-derives its own.

Two behaviour changes are consequences of the closure, not new features:
`--check` now honours `--subset`/`--exclude`/`-g`/`--skip`/`-m` exactly as
`apply` does, prints the same `Subset filter '...': N selected` line, and
exits 0 when only resources outside the selection are drifted; and
`apply -r x` (and `-g`, `--subset`) now also converges `x`'s dependencies when
they are not already converged, so `-r x` whose one dependency is already
converged reports `1 converged, 1 unchanged` where it previously reported
`1 converged, 0 unchanged` — the dependency was always required, it is now
also verified rather than silently assumed. `--subset` no longer refuses a
resource for a `depends_on` outside its glob. Unscoped `apply` (no selectors)
is unchanged for every valid config; a config whose graph is invalid (a cycle,
an undeclared `depends_on`) is now refused before any SSH socket is opened or
the drift gate runs, with the same message as before (the members of a cycle
may be listed in the other order).

Two refinements the review quorum forced: a negative selector that removes
every selected resource (`--exclude '*'`; a negative that removes the target but
not its closure, `--subset x --exclude x` with `x -> y`, still runs `y`; machine
narrowing that empties the frame keeps converging nothing, as GH-211 pinned) is now
refused with `no resources remain: ... removed every selected resource` instead
of converging nothing at exit 0, and `make`'s stripping of an unrequested phony
target now contracts the `depends_on` edges through it (`a -> phony -> c` keeps
`a` after `c`) instead of scrubbing them, which could reorder a goal ahead of
its transitive prerequisite.

The standalone `forjar check` command (not `apply --check`) resolves its own
`-r`/`-t` through the same resolver as a deliberate consequence, not a second
fix: `check -r <id>` now also checks `<id>`'s `depends_on` closure, and a typo
in `check -r` or `check -t` is refused up front (the FJ-2723 house rule) rather
than silently reported as `0 pass, 0 fail` at exit 0. (PMAT-160)

**One state dir shared by a fleet of stacks warned on every apply and said
`undo` would refuse — it doesn't (#469).** Measured 2026-09-05 against
`paiml/infra`: one `state/` dir serves six machine manifests
(`machines/<m>/forjar.yaml`, each with its own `name:`), every one applied
with `--state-dir state`. Two correct applies of different configs in a row
each printed the #377 warning ("state dir ... was last applied by stack
'...'; this apply re-stamps it ... `forjar undo` refuses this combination"),
although each touched only its own lock section — the lock's machine and
output maps were already keyed by config name, but the stamp recording "who
last applied here" was a single value, so any different name looked like a
rename.

The stamp (`forjar.lock.yaml`'s `stacks:` map, schema `1.1`) is now keyed by
name exactly as the rest of the lock is; `apply` writes only its own name's
entry and warns on exactly two conditions: the SAME name last applied from a
DIFFERENT `-f` — #377's original case — or a machine this apply would write
recorded under ANOTHER stack's entry, because generations and per-machine
locks are keyed by machine name alone and two stacks sharing one would
overwrite each other's history. The one-state-dir-many-stacks layout above
now produces zero warnings on `apply`; a different name applying into the
same dir is the supported case, not a wrong-stack condition. Outputs merge
per stack instead of being replaced wholesale, so a second stack's apply no longer
wipes the first's `{{stack.*}}` values, and `forjar status` now attributes
each machine to the stack that actually wrote it rather than to whichever
config applied last.

`apply`, `forjar status`, and the `stack_conflict` warning above are what
this fix covers — `undo`, `undo --resume`, and `rollback` are not.
Restoring a generation replays a whole snapshot, and a snapshot is not yet
split per stack, so restoring one name's generation would revert every
stack sharing the dir. Until stack-scoped restore lands, all three refuse
outright whenever the state dir holds more than one stack, regardless of
which name's generation was asked for: `refusing to restore generation N:
state dir <dir> holds N stacks (<names>); Stack-scoped restore is
PMAT-162`. A dir holding exactly one stack undoes and rolls back exactly as
before. Stack-scoped restore (schema `1.2`, owner and machines recorded per
generation) is tracked as PMAT-162 ("GO: generation ownership and
stack-scoped restore").

A rename is one lineage: applying the same config file under a new `name:`
retires the old name's stamp into the new one — its machines and output keys
move with it, `apply` prints one `note: stack '<old>' renamed to '<new>' in
<dir>` line, and the dir stops counting as two stacks, which had refused the
renamed stack's own `undo` for ever (PMAT-171). The apply `undo` runs
underneath itself now stamps the dir as the stack that INVOKED the command,
from the `-f` that invoked it, rather than as the identity of the generation
it is replaying — that config carries the name the stack had *then*, and the
rollback restores that generation's lock just before the replay, so an undo
used to write the old name straight back and un-rename the stack it had just
reverted (PMAT-172).

A `1.0` lock (single stamp in the top-level `name:`) migrates the first time
it is read: the old stamp becomes that name's entry with no recorded `-f`
(1.0 never recorded one), which matches any `-f` on the one apply
immediately after the upgrade and is pinned by it — a deliberate one-apply
quiet window, after which the usual same-name-different-file check applies.
Migration is one-way: an older forjar that re-saves a migrated (1.1) lock
keeps `name:` as whichever stack applied last but drops the `stacks:` map,
so mixing forjar versions against one state dir is not supported.
Deliberately unchanged: the #377 warning and refusal text for a genuine
wrong-stack apply, and every per-machine and per-config lock section's own
schema.

Retention keeps what it cannot attribute, in BOTH directories it sweeps. An
apply into a state dir holding more than one stack already kept every named
snapshot (`snapshots/`); it now also keeps every numbered generation
(`generations/`), printing `note: generation gc skipped: state dir holds N
stacks (PMAT-162)` once per sweep. Generations are numbered per state dir, so
the sweep that trimmed them to `policy.snapshot_generations` was deleting the
generations a neighbouring stack's `undo` would have targeted — and unlike a
snapshot there is no named copy to fall back on. The condition is one helper
(`state::stamp::retention::skip_note`) both sweeps ask, so `apply`, `destroy`
and the `forjar generation gc` verb inherit it together; a dir with one stack
prunes to its keep count exactly as before, oldest generation first
(PMAT-182).

The wrong-stack guard compares the recorded `-f` exactly, like every other
reader of it. A stamp records its config relative to the state dir
(`../forjar.yaml`), and the guard was asked without knowing which dir the lock
came from, so it fell back to matching by the tail of the path — under which
`../forjar.yaml` names every `machines/<m>/forjar.yaml`. The one condition the
guard exists for, the same `name:` applied from a different file, was therefore
silent in exactly the layout it was written for: `apply` did not warn and `undo`
did not refuse. `state::stack_conflict` now takes the state dir its two callers
always held, and the tail comparison is deleted rather than narrowed. Portability
is unchanged — the same layout in another checkout, config and state moving
together, is still the same stack — and a stamp with no recorded file (the 1.0
migration's one-apply window) still matches nothing (PMAT-183).

### Release engineering (no forjar behaviour changes; the paragraphs above are the behaviour changes gate H reconciles)

- `forjar-dogfood` is a release blocker (PMAT-163, #476). Eight standing gates
  under `scripts/dogfood/` — harness receipt, `pmat comply`, the CLI/MCP/HTTP
  surface measured from the built binary against the committed ledger
  `docs/audits/surface_audit.csv`, executable README and cookbook claims, a
  quorum receipt per merged PR, 95 % line coverage with `cargo mutants
  --in-diff`, `pv` contract depth, and the CRUX reconciliation — run as
  `make dogfood`, `make dogfood-release`, `make dogfood-published VERSION=`
  and `make release-check`. Binary provenance is asserted before any dogfood
  claim. The vendored contracts tests that read the aprender corpus (#452,
  PMAT-169) are parked behind the `aprender-corpus` feature under an exact
  ignored-count ratchet.
- The release workflow creates the GitHub prerelease itself, as a draft, after
  the clean-room gate (`--draft --prerelease --verify-tag`), and un-drafts it
  once the asset jobs finish (PMAT-166, #479); `binary-release.yml` is
  dispatch-only and no longer races the tag push (PMAT-170). No workflow runs
  `cargo publish` and no registry secret exists in GitHub.
- `make publish-from-tag TAG=vX.Y.Z` (PMAT-165, #480) publishes to crates.io
  from a detached worktree of the tag with the local credentials file only:
  refusals exit 2, scratch lives outside the worktree, the clean tree is
  re-asserted after the build, the index is polled with a bounded backoff.
- `docs/audits/crux-1.26.0.md` (PMAT-164, #478) compares the two behaviour
  changes above, split into ten behaviours, against Terraform, Ansible,
  SaltStack, Puppet, Make, Nix, Kubernetes and Pulumi; one adopt (stack-scoped
  restore, PMAT-162), the rest rejected with rationale.
- `docs/specifications/forjar-state-generation-ownership.md` v10 (PMAT-162,
  #481) is the reviewed design for generation ownership and stack-scoped
  restore; nine three-lane review rounds; implementation ships in 1.27 and no
  restore semantics change before it.
- `docs/audits/triage-1.26.0.md` records the disposition of every open issue
  and PR at the cut; the roadmap carries a ticket for every deferral.
- Release-day rule: the Friday-only publish rule was overridden by operator
  directive (2026-09-06). The release receipt written after the publish,
  `docs/audits/release-1.26.0-receipt.md`, records it with the day the publish
  actually happened.

## [1.25.2] — 2026-09-05

**`sudo: true` ran nothing for a non-root user.** Since #390-E the privilege
wrapper handed the generated script to the elevated shell on descriptor 3
(`sudo bash /dev/fd/3 3<<'FORJAR_SUDO'`), and sudo's `closefrom` default closes
every descriptor >= 3 before exec — so the elevated bash reported
`/dev/fd/3: No such file or directory` and exited 127 on apply, check and
`state_query` alike, since all three share the wrapper. Every `sudo: true`
resource on every non-root target was affected, and the unit tests stayed green
for the whole life of the defect because they asserted the TEXT of the form.
The script now crosses as a `mktemp`'d 0600 file removed by an `EXIT INT TERM`
trap on every path, sudo refusing included; `timeout:` keeps its fd-3 form,
which is opened by the elevated bash itself and so survives `closefrom`. A
`disk_budget` with `sudo: true` re-converges exactly once after upgrading, by
design: its desired-state hash covers the generated script text.

The falsifier is ungated and needs no privilege (#464): a fake `sudo` first on
PATH closes every inherited descriptor >= 3 and execs its arguments, and probes
itself by running the old form through the same fake and requiring exit 127.

Release-pipeline repairs, both found by the v1.25.1 backfill: `verify` reads the
ROOT crate's version rather than `.packages[0]`, which is `forjar-contracts`
0.31.2 and failed the v1.25.0 and v1.25.1 tags (#458); and `dist --all` is given
`--version <tag>`, without which it cannot embed real checksums (#459).

This release also carries `tests/falsification_version_matches_manifest.rs`: the
binary's `--version`, `Cargo.lock`'s own `forjar` entry and this changelog are
each checked against the version in `Cargo.toml`. The lockfile leg is #131 — the
bump every v1.4.x tag committed without its refreshed `Cargo.lock` — asserted
from inside the suite, where the pre-push quorum gate looks, rather than only in
`ci.yml`'s `lockfile-preflight` job, which can speak only on a PR.

### Pull requests in this release (6)

- #430 docs(audits): PMAT-137 receipt — forjar 1.25.1 on crates.io, S6 GO
- #458 ci(release): verify reads the ROOT crate's version, not .packages[0]
- #459 ci(release): dist --all needs --version <tag>
- #460 docs(audits): jidoka row — dist --all needs --version on the v1.25.1 backfill
- #461 docs(audits): jidoka row — homebrew publish needs the HOMEBREW_TAP_TOKEN secret
- #464 fix(codegen): sudo transport via a private temp file — sudo closes fd 3 (PMAT-159)

## [1.25.1] — 2026-09-04

Publishable again. `v1.25.0` was tagged and its GitHub release built, but `cargo publish` refused it: #436 (the contract crates moved in-tree) had left `package.publish = false` on the root crate, so 1.25.0 never reached crates.io. 1.25.1 is 1.25.0 with that line removed and nothing else — the crate-release probe (build from the artifact, install, downstream link, README claims) passes on it. Everything under [1.25.0] below applies.

### Pull requests in this release (2)

- #454 release: v1.25.0 — the CRUX audit release (PMAT-137)
- #455 docs(readme): depend on forjar "1.25" (crate-release probe P6)

## [1.25.0] — 2026-09-03

This release closes the CRUX architecture audit (`docs/specifications/forjar-architecture-crux-audit.md`, PMAT-137): fifteen findings E01–E15 were each falsified, fixed or triaged with a cited reason, every fix landed through the adversarial quorum gate with a receipt under `.quorum/`, and the implementation receipt is `docs/audits/impl-PMAT-137-receipt.md`.

### Highlights

- **Convergence is honest again.** The desired-state hash covers every resource field (#419, E01); `lifecycle.ignore_drift` names one field instead of switching a resource off, and a cron job is observed as one block (#451, #360/#362); `destroy` records the generation it produced, leaves no stale BLAKE3 sidecar, and `undo` now destroys what the target generation does not hold instead of only announcing it (#450, #449).
- **Verification verbs verify.** Three "verify" verbs read the signature they verify (#420, E03); `prove` fails on UNKNOWN and `provenance` says its attestation is unsigned (#425, E14); the lock signing key comes from a file or the environment, never argv (#426, E13).
- **Secrets stay out of transcripts** — redacted or suppressed in run logs, never staged by `--auto-commit` (#427, E04).
- **One scheduler.** The sequential executor is the wave scheduler at width 1; the second implementation is gone (#439, E09). `--canary-machine` and `--refresh-only` reach the operator gate, which is positional now (#441, #374). A saved plan applies, with every gate on, and says what it forced (#437, #363/#368/#378).
- **Policy rules scoped to a multi-word type match, and rules without an id are distinct** (#440, #366/#369).
- **The store scores only what executes**, and the derivation sandbox refuses by name rather than reporting a hash for a build that never ran (#444, E06/E07).
- **MCP:** the drift verb asks the target and discloses its denominator (#424, E05); the verb surface honours the workspace and the server sends annotations (#438).
- **Apply opens ControlMaster before the drift gate; the gate is scoped and bounded** (#421, E02).
- **Repo hygiene:** the contract crates live in-tree as workspace members (#436, #423); the quorum gate judges the commit, not the working tree (#442); the yanked `spin 0.9.8` is off the lockfile (#443, #364); a failed task's stdout, the parallel wave's run log, and `--json` error fields are all reported (#392, #398, #399, #390); the proofs lane builds in one directory per job with a per-runner cargo home (#448, #447).

### Triaged, not implemented in this release (reasons on the tickets)

E08 (#411) SSH sessions per resource, E10 (#413) CLI surface cut, E11 (#414) facts model, E12 (#415) host-consulting plan, E15 (#417) error taxonomy; follow-ups #432–#435, #445, #446, #452 (vendored `forjar-contracts` tests are not run by any lane).

### Pull requests in this release (25)

- #397 fix(codegen): timeout:/sudo: nested shells lose strictness, stdin, and their own script (#390-E)
- #398 fix(executor): parallel wave path wrote no run log and skipped verification (#390-A, #390-B)
- #399 fix(executor): --json reported error:null for every failed resource (#390-C)
- #402 fix(quality): task.rs sat 26 lines over the limit on main, and no CI lane could see it
- #418 docs: CRUX audit — architecture, performance and competitive research (E01–E15)
- #419 fix(planner): hash the whole resource — 35 of 122 fields were reported `unchanged` forever (#403, CRUX E01)
- #420 fix(sign): three "verify" verbs never read the signature they verified (#405, CRUX E03)
- #421 perf(apply): open ControlMaster before the drift gate; scope and bound the gate (#404, CRUX E02)
- #424 fix(mcp): the drift verb asks the target, declines the config's shell, and discloses its denominator (#407, CRUX E05)
- #425 fix(prove,provenance): UNKNOWN fails the proof, the attestation says unsigned, the chain nobody built is withdrawn (#416, CRUX E14)
- #426 fix(lock): the signing key comes from a file or the environment, never argv (#408, CRUX E13)
- #427 fix(security): secrets are redacted or suppressed in run transcripts, and --auto-commit never stages them (#406, CRUX E04)
- #436 build(contracts): the contract crates live in-tree as workspace members (#423)
- #437 fix(plan-apply): a saved plan could not be applied, applied with every gate off, and lied about what it forced (#363, #368, #378)
- #438 fix(mcp): the verb surface ignored the workspace, the server sent no annotations, and the docs carried a copy of the surface (#367, #371, #375)
- #439 fix(executor): one wave scheduler — the sequential path is width-1 waves, and the second implementation is gone (#412, CRUX E09)
- #440 fix(policy): a rule scoped to a multi-word type was silently inert, and un-id'd rules sharing a message were one rule (#366, #369)
- #441 fix(apply): --canary-machine and --refresh-only never reached the operator gate; the gate is positional now (#374)
- #442 fix(ci): the quorum gate judged the working tree, 14 tracked files were gitignored, and the coverage guard had a hole (#400, #401, #386)
- #443 build(deps): Cargo.lock pinned the yanked spin 0.9.8 through wasmi, and the audit lane forgave it (#364)
- #444 fix(store): stop scoring a store nothing enforces, and refuse the sandbox by name (#409, #410 — CRUX E06/E07)
- #448 ci(proofs): one build directory per job on the self-hosted runners (#447)
- #450 fix(destroy,undo): the destroy generation carries the config that produced it; destroy drops the stale sidecar; undo destroys what the target lacks (Closes #449)
- #451 fix(drift): ignore_drift names one field, and a cron job is one block (#360, #362)
- #453 feat(cli): forjar exec, forjar facts, forjar doctor --machine — one-off remote exec, host facts and remote diagnosis (#446)

### Fixed

**`apply --canary-machine` converged the whole fleet past the operator gate, with a
`--yes` nobody typed (#374).**

`check_operator_auth` was the first line of `apply_execute` — the *last* stage of the
apply dispatcher — and every early exit returns above it. So with
`allowed_operators: [alice]` on two machines:

```text
forjar apply --operator mallory --yes                      -> not authorized  EXIT=1
forjar apply --canary-machine sandbox --operator mallory   -> 2 machines converged, EXIT=0
forjar apply --refresh-only --operator mallory             -> every lock rewritten, EXIT=0
```

`--pre-script` had the same shape: `apply_pre_checks` ran the operator's script and
*then* refused. #370 patched exactly one of these exits (`--plan-file`) at its own call
site; a gate each exit has to remember is not a gate, so the check now runs in
`dispatch_apply_cmd` before any exit, hook or backup.

Second, independent defect in the same command: `cmd_apply_canary_machine` hard-coded
`yes = true` into both legs. A flag whose whole promise is "one machine first, so you
can look" rolled the remaining fleet out with no confirmation prompt — for *authorized*
operators too, needing no misconfiguration at all. `--yes` is now threaded from the
command line and each leg asks in turn.

### Changed

**The read-only `apply` modes stay ungated, deliberately (#374).** `--check`,
`--diff-only`, `--output-scripts` and `--dry-run-{graph,cost,verbose}` change nothing
and print what the ungated `forjar check` / `plan` / `graph` verbs already print to
anyone — none of which accepts `--operator`. Gating them buys no confidentiality and
costs a real refusal: `check_operator_auth` iterates *every* machine regardless of
`--machine`, so an operator listed on one machine would lose `apply -m theirs --check`.
This is the same line #370 drew when it left `plan --out` ungated, and both directions
are pinned by tests in `tests/falsification_canary_apply_is_authorized.rs`.

A read is only a read if the *invocation* is. `--check`, `--diff-only` and
`--output-scripts` exit from `apply_mode_exits`, which sits *below* `apply_pre_checks`,
so `apply --check --pre-script deploy.sh --operator mallory` used to run `deploy.sh`
and then print check results with no refusal anywhere. An invocation carrying
`--pre-script`, `--pre-flight` or `--webhook-before` is therefore gated in every mode.

### Upgrade note — `sensitive:` is a new `Resource` field, so every hash moves once (#406)

Since #403 the desired-state hash covers every serialised field of
`Resource`, so adding `sensitive:` (this release) moves every recorded lock
hash: the first `forjar apply` after upgrading replans every resource as
`Update` once, and every `state: absent` resource as `Destroy` once. This is
the same one-time re-converge #403 documents for any new field; `forjar
reseal` is NOT the migration — `plan` then one `apply` is.


### Fixed

**The desired-state hash covered 35 of 122 fields, so changed config was
reported `unchanged` and never applied (#403, CRUX audit E01).**

`hash_desired_state` was a hand-maintained ALLOWLIST — 14 core fields, 20
phase-2 fields, the type. The other 76 fields were not hashed at all, including
identity-bearing ones: `uid`, `groups`, `ssh_authorized_keys`, `tag`, `repo`,
`binary`, `install_dir`, `driver_version`, `cuda_version`, `checksum`,
`quantization`, `script`, `timeout`, `working_dir`, `sudo`, every `budget_*`,
`backup_*` and `archive_*` key.

`plan` returns `NoOp` iff the recorded lock hash equals that hash, and `apply`
then reports `unchanged` and skips the resource. So editing a release tag, a
user's uid or SSH keys, a GPU driver version, a model checksum or a task's
working directory after first convergence changed nothing on the machine, and
said so in green. Measured: two six-resource configs differing in eleven
identity fields produced byte-identical `state.lock.yaml` files while
`forjar codegen --phase apply` emitted visibly different scripts. Patched
piecemeal at least five times (FJ-127, FJ-035, GH-206, #390, FJ-036) — once per
field, never generally.

The hash is now a canonical serialisation of the whole resolved `Resource`
minus an explicit denylist of non-identity fields (`depends_on`, `machine`,
`tags`, `arch`, `resource_group`, `when`, `count`, `for_each`, `lifecycle`,
`triggers`, `phony`). An allowlist fails silently — a field added later is
simply never converged; a denylist fails loudly.
`planner::tests_hash_completeness` reflects over the serialised `Resource` and
fails if any field is neither hashed nor denylisted, the guard
`parser::tests_known_fields_completeness`, `resolver::tests_completeness` and
`types::resource_type_all` already have. Folding in the rest also forced 45 new
entries in the observability registry (`core::observe`), which had been
classifying a third of the desired state.

### Upgrade note — every resource replans as `Update` once

This is a hash-identity migration. The canonical form carries an explicit
generation marker (`forjar-desired-state-v2`), so no lock hash written by an
older forjar can match one written by this version, and the first `forjar plan`
after upgrading shows every resource as `Update`.

**Resources declared `state: absent` show as `Destroy`, not `Update`, and
re-run their destroy step once.** `determine_absent_action` uses this same hash
to tell "already converged to absent" from "converged as present, now
redeclared absent", so a generation bump puts every absent resource back in the
first bucket. The destroy paths are written to be idempotent (`file` emits
`rm -rf`; `user` puts `userdel` behind an `id` guard) and
`lifecycle.prevent_destroy` still blocks the action — but read the plan before
applying it.

That is correct, not a regression: forjar cannot know whether the 76 previously
unhashed fields drifted while nothing was watching them, so it re-converges
rather than assuming they did not. Run `forjar plan` first, then one
`forjar apply`; the second plan is clean. `forjar reseal` does NOT shortcut
this — it regenerates BLAKE3 integrity sidecars for a lock file and never
touches the recorded desired-state hashes.

Note for maintainers: because `Resource` has no `skip_serializing_if`, ANY
future release that adds a `Resource` field moves every recorded hash the same
way and needs the same note. See the `planner::hashing` module header.

## [1.24.0] — 2026-09-01

### Added

**A pre-PR quorum gate — evidence for a claim, enforced (#390).**
`docs/specifications/quorum-spec.md` + `scripts/quorum-gate.sh` +
`scripts/quorum_evidence.py`. A branch cannot be pushed until a diff-bound receipt
shows its claims survived four mandatory lanes: CRUX (competitive survey, ≥3 named
systems), adversarial refutation, an independent `agy /teamwork` review, and a pmat
MCP pass that must include `analyze_vacuous_tests` by name.

The motivation is #390 itself: a reporter, a maintainer, and a merged fix all
operated for days on a false story while every test stayed green. CI checks the
code; nothing checked the story.

The receipt is bound to the diff via `git hash-object`, so it cannot be recycled or
outrun by an edit, and the evidence must be **committed** — a working-tree-only
digest passes locally and fails in CI, the worst failure mode a pre-push gate can
have. The check with teeth is citation anchoring: ≥33% of adjudicated claims must
cite a `path.rs:N` that resolves **at the merge-base**, the one tree the pusher did
not author.

`.quorum/enforce.json` scopes who is *blocked*; everyone else gets advisory mode —
all checks run and all findings print, but the push is never refused. A contributor
without an agent stack, or out of model credits, uses `QUORUM_SKIP="reason"`. That
skip is refused for an enforced author, who gets a committed `waived.reason`
instead: visible in the PR diff, unsettable from the environment. Bypass exists;
silent bypass does not.

Hardened by its own methodology. An independent review of the first draft returned
REDESIGN and found four bypasses, all verified before being fixed: `QUORUM_BASE=HEAD`
emptied the diff, a local branch named `main` took the exemption while pushing a
feature ref, `sha256sum` would exit 127 on macOS under `set -e`, and the
falsification could name any pre-existing green test. It also argued the kill rule
down from majority-vote to *any un-countered substantive objection* — IETF rough
consensus, and because LLM refuters do not fail independently.

Honest limit, stated in the spec: it proves scrubbed, diff-cited, unrecycled prose
exists and matches the tallies. It does **not** prove a quorum happened.

### Fixed

**`completion_check` was never folded into `hash_desired_state` (#391).** Editing
only the check left the lock hash unchanged, so a lock entry sealed against the OLD
check compared equal to the NEW one and `plan` reported `NoOp` over a resource whose
declared condition had genuinely changed. Same defect class as FJ-035's
`overlay_hosts` fix. This is a real gap and a different half of #390 — it could not
fix the reported symptom, because that defect was never in the hash.


**A failed task's STDOUT never reached the operator, and the failure was named
wrong (#390).** An operator building llama.cpp with CUDA on `gx10` ran
`forjar apply` six times, editing `command:` between runs to add `echo`,
`nvcc --version` and `grep GGML_CUDA` diagnostics. Not one of them ever
appeared. The two `CMake Warning` lines appeared every time, byte-identical.
They concluded — reasonably, and wrongly — that forjar was replaying a cached
transcript, and filed a caching defect.

Nothing was cached. Seven independent reproduction lanes, one over a real SSH
transport, proved with append-only counter files that the command re-ran on
every single apply. The whole symptom was stream routing. The operator's only
failure line was built as

```rust
format!("exit code {}: {}", out.exit_code, out.stderr.trim())
```

in `resource_ops.rs` and, duplicated, in `machine_wave.rs`. `out.stdout` is not
truncated there — it is absent from the expression. `echo`, `nvcc --version`
and `grep` write to STDOUT; cmake's warnings and llama.cpp's own bare
`message("CMAKE_BUILD_TYPE=...")` (CMake NOTICE mode) write to STDERR. So which
lines survived was decided purely by stream, and the message could not change
no matter what was edited — it is a pure function of the exit code and stderr.
"Byte-identical across six runs" was forced by construction, not by a cache.

The headline also named the wrong failure: the command exited 0 every time.
What exited 1 was the `completion_check` GH-254 re-asserts at the end of the
generated script. Six builds were spent hunting a compiler error that never
happened, under a line reading `exit code 1`.

Every failure message on the apply path is now built in one place,
`core::executor::failure_text`, which:

- prints BOTH streams, labelled, with the true byte count, excerpted head AND
  tail (~2 KB per stream). Head as well as tail is load-bearing: #390's
  diagnostics ran *before* the build, so a conventional tail-only window would
  have hidden them a seventh time. This is also the first ceiling this string
  has ever had — it previously went unbounded into an append-only event log.
- distinguishes `NOT CONVERGED` from `FAILED` and quotes the resolved
  `completion_check` verbatim, so the thing that is actually false is named.
- names the absolute path of the run log and the `forjar logs` command that
  renders it — but only when the writer reports it actually wrote one — and
  warns when `--state-dir` is relative (the default), which is how a stateless
  CI runner deletes the evidence with the checkout.
- refuses to claim "the command itself exited 0" for a task declaring
  `timeout:` or `sudo:`, whose nested `bash` does not inherit
  `set -euo pipefail` (tracked as #390-E).

This also closes the mirror-image defect: `output_verify::verify_against_host`
reported stdout and DESTROYED stderr — the branch every `type: task` with no
`completion_check` reaches. Five constructors across the executor disagreed
about which half of a failure to discard; a ratchet test now holds each file to
a budget so a sixth cannot be added quietly. Run logs also stop recording
`type: unknown` for every resource.

Follow-ups filed rather than folded in: #390-A (the parallel wave path writes no
run log at all), #390-B (that path also skips post-apply verification),
#390-C (`--json` still reports `error: null` for a failed resource),
#390-E (the nested-shell `set -euo pipefail` hole).

### Removed

**Three "verify" commands that never read a signature (#405, audit E03).**
`forjar sign --verify` deserialised the sidecar's `signature` and `signer`
fields and then compared only a BLAKE3 content hash. Editing the sidecar to
`"signature": "deadbeef", "signer": "root@prod"` still printed
`{"valid": true, "signer": "root@prod"}` and exited 0. `forjar sign --pq
--verify` made the same non-check twice and reported "both signatures valid".
`forjar lock-verify-hmac` re-hashed each lock into `let _hash`, discarded it,
counted the lock as `verified`, and returned `Ok(())` — and looked for the
signature at `<state>/<machine>.lock.yaml.sig`, which is not where `lock-sign`
writes it. A CI gate built on any of the three was green by construction.

Subtracted rather than implemented, which is what #405 asked for:

- `forjar sign --pq` and `cli::pq_signing` are gone.
- `forjar sign` is now **`forjar digest`** — recording and re-checking a BLAKE3
  hash was all it ever did. The sidecar moves from `<recipe>.sig.json` to
  `<recipe>.digest.json` and no longer carries `signature`, `signer`, or the
  false `algorithm: blake3-hmac`; `--signer` is gone with them. This is tamper
  evidence, not authenticity: there is no key, so anyone who can edit the
  recipe can recompute the sidecar beside it.
- `forjar lock-verify-hmac` is gone. `forjar lock-verify-sig --key K` already
  recomputes `blake3(lock ++ key)` and compares it, and is the command to use.

About 40 unit tests went with the modules. None of them could fail on a forged
signature, because the code they covered never read one — the closest,
`test_cmd_recipe_sign_verify_tampered`, mutated the recipe, the one input that
was checked. `tests/falsification_e03_signatures_are_read.rs` replaces them
with the assertion the issue asked for: no forjar verb may accept a forged
signature and exit 0. Verified RED against the unfixed tree first.

Adversarial review of that change found the same defect shape surviving in the
verb that replaced them: `digest --verify` deserialised the sidecar's
`algorithm` field and copied it into the verdict beside `"valid": true`, while
the check that actually ran was BLAKE3. A sidecar edited to
`"algorithm": "ed25519-dsse"` printed
`{"valid": true, "algorithm": "ed25519-dsse", "reason": "digest matches"}` and
exited 0. Verify now requires the recorded algorithm to be `blake3` — anything
else is `valid: false` — and reports the algorithm it computed, never the one
the sidecar claims.

## [1.23.1] — 2026-08-30

Two fixes shipped as a patch because the first one is the difference between
a CI lane that measures a fleet and one that measures nothing.

### Fixed

**`forjar drift` refused to run without a state dir, so a CI lane could never
measure anything (#385).** `state/` is gitignored in paiml/infra — the lock
lives on whichever box ran `apply` — so every checkout of the fleet's nightly
drift lane hit this, and had since the lane was written:

```
FAIL gx10         forjar drift exited 1: error: cannot read state dir .../infra/state
drift-tripwire: 0 of 2 requested machine(s) measured
FAIL: no machine was measured — this run measured NOTHING
```

#380's own reasoning says why the refusal was wrong. For a `type: task` the
observable is an ASSERTION, not a baseline: a `completion_check` that fails
right now is drift whether or not anything was ever written down about it. A
run with no lock can still execute every task check and give a TRUE answer
about the host — it simply cannot hash-compare `File`/`Image` resources, which
is a *smaller* answer, not an invalid one.

An **absent** state dir now walks the config instead of the lock, runs the
assertions, and reports the census with the remainder attributed to
`no lock (never applied from here)`:

```
Checking gx10 (no lock — assertions only)...
  inspected 1 of 2 resource(s) in scope: task 1
  skipped 1: no lock (never applied from here) 1
  DRIFTED: runner-scope-and-labels (completion_check fails on gx10: task=pending)
```

`--tripwire` exits on the findings rather than on the missing directory, and
`--json` carries the same census (`skipped_by_reason`), which is the surface
the infra lane parses. `--dry-run` previews the same population through the
same predicate, so the preview cannot promise work the run will not do.

Two neighbouring faults deliberately stay fatal, because collapsing them into
"never applied from here" would be the same reported-not-measured defect in a
new place:

- a state path that is **present** and unreadable — wrong mode, not a
  directory, a dead mount — still exits 1 with `cannot read state dir`;
- **no state dir and no config** leaves nothing to assert and nothing to
  compare, and is refused rather than answered.

**The `Coverage` lane cached a 70 GiB tree onto a runner that size, and
`actions/cache` called the resulting ENOSPC a warning (#386).** `cargo
llvm-cov` here builds 242 integration test binaries plus the lib and bin
unit-test binaries, all instrumented, all carrying full DWARF — measured at
70.70 GiB in 19,070 files. The lane then asked `actions/cache` to write a
second, compressed copy of that tree onto the same filesystem:

```
zstd: error 70 : Write error : cannot write block : No space left on device
##[warning]Failed to save: "/usr/bin/tar" failed with error: ... exit code 2
```

A failed SAVE is downgraded to a warning, so every *green* run of this lane had
already filled the runner's disk and said so where nobody reads — and since the
save never completed, the cache never existed: consecutive runs on an identical
key both reported `Cache not found for input keys`. Eventually the runner's own
Worker process died writing its own diag log, which is why the failing run had
no logs at all. The `target` cache is gone from hosted jobs, and
`tests/falsification_hosted_jobs_do_not_cache_target.rs` fails if it comes back.

## [1.23.0] — 2026-08-30

Three defects, each of which cost a machine or an artifact: drift could not see
the guards a fleet declares, forjar could not replace its own running binary,
and the release lane shipped archives from previous tags.

### Fixed

**`apply --plan-file` ignored `--dry-run` and `-m`.** `cmd_apply_from_plan` took
neither argument, and the `ApplyConfig` it built hard-coded `dry_run: false,
machine_filter: None`, so:

```
$ forjar apply -f forjar.yaml --plan-file p.json --dry-run
Plan applied: 1 converged, 0 unchanged, 0 failed
$ echo $?; test -f alpha.txt && echo CREATED
0
CREATED
```

A two-phase plan/review/apply feature whose `--dry-run` converges the machine
instead of previewing it is the worst available default. `--dry-run` now prints
the reviewed plan and applies nothing.

`-m` **intersects** the reviewed scope — a selector on `--plan-file` may only
narrow the reviewed delta, never widen it — and an EMPTY intersection is now an
error naming what the plan does cover, rather than an apply of nothing that
exits 0. The other three selectors join it below.

**A re-sealed plan could still claim "no changes", and the first fix closed
only the empty case.** The seal is an unkeyed BLAKE3 hash, so anyone who can run
`forjar` can compute one: copy `config_hash` and `state_hash` verbatim out of an
honest plan (neither leg moves), rewrite the body, recompute the diff leg and
the composition through the public `plan_seal::digest` API, and `apply
--plan-file` printed `Plan has no changes to apply.` and exited 0 with a create
still pending.

The 1.20.1-era claim that `check_body_partition` "still refuses a
zero-the-counters edit whose author ALSO recomputed the seal" was **false** and
has been deleted from the module docs. `0/0/0/0` over an EMPTY change list
partitions perfectly well; that check catches a plan claiming zero *while
listing several*, and the attack empties the list.

The repair for that — `apply --plan-file` re-plans and compares — was right, but
the clause covering an empty body keyed off `plan.changes.is_empty()`, a
syntactic accident. What decides whether anything executes is
`PlanScope::from_plan`, which skips `NoOp`. So on a PARTIALLY converged stack
— every real deployment — the same attack works without emptying anything:
delete the one pending line and keep an honest `no_op` line beside it. Counters
still partition (0/0/0/1), the list is not empty, the scope is:

```
$ forjar apply --plan-file forged_delete.json --yes
Plan has no changes to apply.
exit=0                                    # alpha STILL PENDING
```

The obvious repair — use `scope.is_empty()`, the predicate three lines below —
is **wrong**, and the reason is the interesting part of this fix. `forjar plan
-r bravo --out` over an already-converged `bravo` writes `changes: [bravo
no_op]`, counters `0/0/0/1`, empty scope: the SAME DOCUMENT, byte for byte.
That plan applies cleanly today and must keep doing so, or every idempotent CI
loop over a filtered plan starts failing. No predicate over the document can
separate a narrow plan from an edited one, because the format could not say
which it was.

So the format says it now. `forjar-plan-v2` carries a `selectors` record —
the `-m`/`-r`/`-t`/`-g` the plan was written under — sealed into the diff leg,
and `apply --plan-file` re-plans **through those selectors** and requires
agreement in BOTH directions:

- every pair the body NAMES must carry the action the planner gives it (catches
  relabelling a create as `no_op`);
- every non-`NoOp` change the planner PRODUCES must be named by the body
  (catches deleting the line instead, and catches emptying the list).

Two directions, one predicate, and no special case for emptiness — which is what
the two evaded checks both were. `plan` and `apply --plan-file` now compute
their plans through ONE function (`cli::plan_compute::plan_filtered`), because a
second spelling of "the planner plus the four selectors" would make the
comparison fire on plans nobody edited.

A forger can still re-seal a document that DECLARES itself narrow, and the
planner will honestly agree with it. What they can no longer do is that
invisibly: the claim has to be in the file, and an empty-scope apply of a
filtered plan now prints the work it is not doing —

```
Plan has no changes to apply.
note: this plan is filtered (-r bravo) and asks for nothing. 1 change(s)
      OUTSIDE its filter are still pending: alpha on web (CREATE).
```

The seal remains what `core::plan_seal` always said it was — integrity, not
authentication. Two-phase *authorization* would need a keyed hash or
`cli::pq_signing`, and is a different feature.

**A `forjar-plan-v1` document can no longer be narrow.** v1 has no `selectors`
record and never will, so "written with `-r alpha`" and "someone deleted the
bravo line" are the same document — and a v1 forgery needs no skill at all,
since there is no seal to recompute. Exempting v1 from the completeness check
would have left the whole defect open behind a one-word `"format"` edit, so v1
gets the strict reading: its body must name every change the planner finds
pending. The remedy is one `forjar plan --out`, which writes v2.

**`apply --plan-file` silently dropped every apply flag except `-m`.** The
`ApplyConfig` it built took exactly one field from the invocation; the other
fifteen were hard-coded:

```
$ forjar apply -f forjar.yaml --plan-file p.json --yes -r alpha
Plan applied: 2 converged, 0 unchanged, 0 failed      # bravo converged too
```

and the same for `-t`, `-g`, `--progress`, `--force`, `--timeout`, `--retry`,
`--parallel`, `--max-parallel`, `--resource-timeout`, `--rollback-on-failure`,
`--trace`, `--refresh`, `--force-unlock` and `--force-tag`. An operator who
believed `--rollback-on-failure` was armed on a plan apply was wrong, silently.
Worse, the doc comment written to fix an earlier FALSE-comment defect supplied a
rationale for it — that the selectors "were already applied when the plan body
was written". True of how the plan was produced; no reason at all to ignore a
flag the operator is passing NOW.

Each flag is now decided rather than dropped:

- **Selectors** — `-m`, `-r`, `-t`, `-g` INTERSECT the reviewed scope. A
  selector may only narrow a reviewed delta, never widen it, and the executor
  already intersects all four with the scope. An EMPTY intersection is an error
  naming what the plan covers, because converging nothing at exit 0 is the
  silent green this whole issue is about. `--dry-run` previews the same
  narrowed set the real run would converge.
- **Knobs** — `--progress`, `--timeout`, `--retry`, `--parallel`,
  `--max-parallel`, `--resource-timeout`, `--rollback-on-failure`,
  `--force-unlock` and `--trace` say HOW the reviewed delta executes and are
  passed straight through. There was never a reason not to.
- **Re-planners** — `--force`, `--force-tag` and `--refresh` are now REFUSED
  with `--plan-file`. They clear the lock entries the planner reads, so they
  change what the delta IS: `--force-tag`/`--refresh` can make a resource
  reviewed as `update` execute as `create`, and `--force` defeats the scope
  outright, because `PlanScope` demotes out-of-scope changes to `NoOp` so
  `triggers` still fire and `should_skip_single` skips a `NoOp` only
  `if !cfg.force`. Refusing costs one re-run; ignoring cost the belief that a
  reviewed plan executed.

GH-208 rides along: the plan path was handed `args.dry_run` alone, so
`--plan-file --dry-run-json` converged for real. It takes the whole dry-run
family now.
### Added

**One quality gate, in core, shared by `forjar lint`, `forjar_lint` and the
pre-apply check.** (Refs #356)

`core::quality_gate::evaluate` runs four checks — bashrs over the generated
shell, plaintext secrets in the config and in the scripts, an opt-in cyclomatic
ceiling, and compliance packs plus in-config `policies:` — and returns one
verdict that every surface renders. `forjar lint` gains `--sarif`,
`--policy-dir` and `--max-cyclomatic`; `forjar_lint` gains `gate_passed`,
`error_code`, `findings[]` and a SARIF 2.1.0 `sarif` object, all additive.

A value sealed as `ENC[age,<ciphertext>]` is ciphertext, not a plaintext
secret, and is not reported — the discrimination that separates this from a
grep for the word `password`.

SARIF results now carry `region.startLine` for the resource's declaration when
that key is in the file that was linted, and the artifact uri is the real path
rather than the literal `forjar.yaml`. `parser::policy_check_to_sarif` is a
projection onto the same emitter, so there is one SARIF emitter in the tree
instead of two.

### Changed

**`forjar lint` and `forjar_lint` gave different answers for the same file.**
(Refs #356)

`cli/lint.rs` dropped every `SC1*` diagnostic and every line inside a heredoc
body; `mcp/handlers.rs` dropped neither, and listed advisory diagnostics the
CLI only tallied. Same verb, two answers, and `tests_parity.rs` never compared
lint. Both now route through `core::quality_gate` and render identically:

- the `SC1*` exclusion is gone. Its comment cited false positives that
  `core::purifier` removed in forjar#285 after linting 1,311 generated scripts
  and measuring ZERO SC1 hits. SC1 is the syntax-error family.
- diagnostics below `Severity::Warning` are dropped on BOTH surfaces. They are
  style advice about shell forjar emits, not shell the operator wrote.
- the gate lints `transport::strip_data_payloads(script)` — the exact text the
  executor validates — so it can no longer refuse an apply over a base64 blob
  or a `content:` heredoc the transport runs without comment.
- lint findings are now rendered as `FJQ-<rule> <resource>[/<phase>]: <message>`.

**`forjar apply --policy-check` widened from compliance packs to the whole
gate.** (Refs #356) It evaluated packs and nothing else, so a config could ship
a plaintext password, or emit shell bashrs rejects outright, and still apply.
The refusal now names `FORJAR_QUALITY_GATE_VIOLATION` and lists every blocking
finding. `validate` and `plan` are deliberately NOT gated: both are read-only
and answer questions, and a gate in front of a question takes away the
operator's route to a fix.

**`lint --policy-dir` runs shell, so it is a CLI flag and NOT a verb
parameter.** (Refs #356) A compliance pack rule of `type: script` is evaluated
by `sh -c`, so pointing the gate at a pack directory executes what the pack
author wrote — measured, not inferred: a pack whose script is `touch <path>`
creates that file under `forjar verb call lint`.

An earlier revision of this entry kept the field on every surface and justified
it by saying `Effects::ReadOnly` meant read-only *with respect to the fleet*,
citing 1.21.0's `ambient_inputs`. That reading is withdrawn. `ReadOnly` means
the invocation writes nothing anywhere — the machine running it included — and
runs nothing somebody else chose, which is the conclusion 1.21.1 reached
independently from the config's side (forjar#372). `policy_dir` is gone from
`mcp::types::LintInput`; `--policy-dir` survives on `forjar lint` and
`forjar apply --policy-check`, where an operator typed a flag whose help text
says it runs shell. Opting in and reading a schema are not the same act.

It is off by default on every surface; in-config `policies:` are declarative
and never execute anything.

`compliance_pack::RuleEvalResult` gained a `severity` field. The gate needs it
to level a per-rule finding, and `compliance_gate::count_severity_failures` was
recovering it by searching `pack.rules` for a matching id — answering "warning"
for any result whose id was not found, so a pack whose ids drifted counted zero
errors and passed the gate.

- **`forjar drift` was blind to task guards, and never said what it had
  inspected** (#380, paiml/infra#380). A `type: task` with a `completion_check`
  is an assertion about the host — the check is the claim, `command` reports the
  violation — and drift only consulted it when the lock happened to carry an
  observed digest, as a hash comparison whose failure printed
  `state query failed:` with an empty message. Where the lock recorded
  convergence but no observation (`state reconstruct`, an apply whose post-apply
  state query failed or timed out), the assertion was never executed at all.
  forjar's own dogfood ledger has carried this since 1.12.3 as
  `drift-and-plan-blind-to-failing-task-completion-check`.

  Drift now executes each converged task's `completion_check` over the same
  transport `apply` uses, under the same 60s bound, and a non-zero exit is
  drift regardless of what the lock recorded. `--no-task-checks` opts out per
  run.

- **`No drift detected.` read identically over sixty-two resources and over
  none.** Every drift run now prints its denominator — inspected versus skipped,
  by type and by reason — in text and in `--json` (`resources_inspected`,
  `resources_skipped`, and a per-machine `census`). Measured on paiml/infra's
  gx10: 62 resources declared, 30 in the lock, and the runner guard that
  prompted the issue in neither number the operator saw.


- **`cp` could not replace a binary that was RUNNING, and `install(1)` left a
  window where it did not exist** (PMAT-136, paiml/infra#386). `cp` opens the
  destination in place, so the kernel refuses it for a file being executed
  (ETXTBSY) and coreutils refuses it for a dangling symlink — the two states
  forjar most needs to repair. Three code paths placed executables with `cp`.
  The cost was a machine: paiml/infra's lambda-labs left forjar undeclared on
  the strength of that failure and drifted to 1.20.1 while the fleet ran 1.21.x,
  which made its own YAML guard NO-GO over 200 files.

  `install(1)` clears both refusals but unlinks then creates: measured at 10611
  absent observations in 396132 stats (2.7%), against 0 in 741725 for
  temp+rename. On a host where 16 runners share one `$CARGO_HOME/bin` that is a
  live ENOENT hazard. All three sites now stage a sibling and `mv -f` —
  `rename(2)` neither opens the destination nor follows it. The
  `cp: not writing through dangling symlink` failure shares the cause and is
  retired by the same change.

- **The release staging directory was a fixed path on runners that are not
  ephemeral** (#324). `/tmp/release-staging` persists between jobs on
  `[self-hosted, clean-room]`, so each release's tarballs were re-uploaded by
  the NEXT one: v1.21.0 staged 6 archives, v1.21.1 10, v1.22.0 14 — exactly +4
  per release, the four self-hosted Linux legs. #324 diagnosed this class and
  fixed only the download side.

  It is also cross-LEG: all four Linux legs share one `/tmp` on one box, and
  each leg's upload step reported 9 and 11 files while packaging exactly one.
  `merge-multiple: true` deduplicates by NAME, which is why v1.21.0 passed while
  already contaminated — only version-stale files changed the union. Every Linux
  artifact has been shipping sibling architectures' archives. Now `RUNNER_TEMP`,
  which is per-job and runner-cleaned; adding `rm -rf` to the shared path would
  have turned a duplicative race into a destructive one.

## [1.22.0] — 2026-08-29

Epic #356: the unified verb surface grows from nine verbs to twelve, the quality
gate becomes one calculation instead of three, and a plan file becomes a sealed
artifact rather than a suggestion. Everything here was built against the real
binary and every fix ships with a test that was verified to fail before it.

### Added

- **`forjar_remediate`** (#356) — a verb that proposes corrections to a config
  and writes nothing. It earns `Effects::ReadOnly` the hard way: the fix set is
  returned as data, and applying it is the caller's separate, explicit act.
- **`forjar_audit` and `forjar_workspace`** (#356). Both existed as CLI leaves
  whose results could only be printed; the provenance trail and the workspace
  identity list are now structured output an agent can consume.
- **Plan sealing — `forjar-plan-v2`** (#356, #358). A plan is now bound to the
  state it was computed against AND to its own body, so a hand-edited plan file
  is rejected rather than silently honoured. The seal covers the `selectors`
  that produced it, which closes the case below.
- **A TOTAL partition of the CLI surface** (`src/verb/partition.rs`). All 193
  CLI leaves are classified `Unified`, `CliOnly(reason)`, or `Pending(issue)`,
  and a leaf that names no bucket **fails the build**. The test walks the live
  clap tree, so a new command cannot quietly skip the question of whether it
  belongs on the verb surface.

### Fixed

- **A `ReadOnly` verb ran shell, and the gate that should have caught it was
  blind** (#356). `forjar_lint --policy-dir` reached `sh -c`. Found by driving
  real MCP stdio rather than by reading the code — a `policy_dir` pointing at a
  directory of policies created a sentinel file on disk through a verb
  published as read-only.
- **`--plan-file` executed the whole config, not the plan** (#356, #358). The
  flag read the plan for its metadata and then re-planned from scratch, so the
  resources actually applied were whatever the config said at apply time, not
  what the operator reviewed and approved.
- **An unsealed v1 plan chose the filters it was checked under** (#358). A plan
  produced with `-r bravo` could be applied without the selector, widening the
  blast radius past what was reviewed. The v2 seal now covers selectors. The
  first proposed fix here — rejecting an empty scope — was measured and
  *withdrawn*: `forjar plan -r bravo --out` over an already-converged resource
  legitimately yields an empty scope, so that rule would have broken every
  idempotent CI loop over a filtered plan.
- **`--plan-file` ignored `--dry-run`** and dropped every flag but `-m` (#358).
- **`forjar lint --fix` deleted every comment in the config it was fixing**
  (#359). The fixer round-tripped through a parse that does not preserve
  comments, so running it cost the user their annotations.
- **The same verb gave two answers depending on the transport** (#356). The
  quality gate was three separate calculations (CLI, verb, pre-apply); it is now
  one implementation in core, so the surfaces cannot disagree.
- **`policy-coverage` was withdrawn from the verb surface** (#369). The unified
  answer was wrong, and shipping a wrong number under a stable name is worse
  than shipping no verb. `forjar policy-coverage` remains a CLI command.

- **`forjar undo` did not undo** (#376). It rolled the lock back to the target
  generation and then re-applied the CURRENT config, which immediately
  re-converged the host to the state it had just walked away from. Three applies
  of `v1 → v2 → v3` followed by `undo --yes` exited 0, printed `1 converged`,
  and left the file holding `v3`. It could not have worked: a generation stored
  only a BLAKE3 hash of the config, never its body, so undo had nothing to
  replay. Present since at least 1.20.1.

  A generation is now recorded AFTER the apply it describes, carrying the
  EXPANDED config beside the lock — expanded because `includes:` bodies and
  `-p` overrides are resolved in the config *value* and absent from the file, so
  recording the raw file left both to be re-read live at replay and converged
  the host forwards again. `-p ver=v3` then undone used to land the host on the
  param's DEFAULT: bytes no generation ever held.

  Where faithful replay is impossible it **refuses** rather than guessing. A
  `file` resource with `source:` takes its bytes from a path the generation
  never captured, so replaying an old config against a newer payload would
  converge forward while stamping the lock with the old hash — after which
  `drift` reports clean over the wrong bytes. Undo now exits non-zero, names the
  resource, and leaves host and lock untouched.

- **`undo` applied the cwd `forjar.yaml` against an unrelated `--state-dir`**
  (#377). `-f` defaults to `forjar.yaml` in the current directory while
  `--state-dir` is separate, so the two could name different stacks and nothing
  noticed: it diffed one stack's generations, applied another's resources, and
  re-stamped the state dir — erasing the evidence they had ever differed. Undo
  now refuses on a `GlobalLock.name` mismatch. It accepts a name the state dir
  has applied under before, read from its own generations, so undoing across a
  legitimate stack rename is never refused.

- **`includes:` silently erased the base config's entire policy block** (#379).
  The merge replaced `policy` wholesale and unconditionally; `Policy` derives
  `Default`, so an include that said nothing about policy handed over a default
  block. Any config using `includes:` therefore lost `tripwire` (drift detection
  quietly off) and `snapshot_generations` (no generation recorded, so `undo` and
  `rollback` were dead) — silently, and without the overwrite warning every
  sibling section already had. Policy is now replaced only by an include that
  declares one.

### Known limitations

- **The running MCP server does not send `readOnlyHint`** (#375). All twelve
  verbs are read-only and `forjar mcp --schema` reports the annotation per tool,
  but `serve()` builds its tool list through a different function, and
  `pforge_config::ToolDef::Native` has no annotations field — so the property
  cannot reach a live client without an upstream change. Prose that claimed
  otherwise has been corrected rather than left to mislead.
- **`forjar apply` authorization is checked below several early-return exits**
  (#370, #374). 1.21.1 closed `--plan-file`; `--canary-machine` still reaches a
  converging apply without passing `check_operator_auth`, and `--refresh-only`
  and `--check` exit above the gate. Tracked with a full ledger in #370.
## [1.21.1] — 2026-08-29

Two defects in 1.21.0 where a promise the call graph does not keep. Both were
found while building epic #356 against the real binary, and both are fixed here
rather than in the next minor because a user could be relying on either today.

### Fixed

- **`forjar_plan` published `readOnlyHint: true` and executed config-declared
  subprocesses** (#372). `src/verb/spec.rs` says `ReadOnly` means "Safe for an
  agent to call unattended" and `src/verb/registry.rs` says an agent "may call
  any forjar verb unattended without risking a change to a machine". Three paths
  made both false, all reachable over `forjar mcp` stdio with nothing but a
  config path:

  | key | reaches |
  |---|---|
  | `ambient_inputs` | `Command::new("bash").arg("-c")` (`core/task/ambient.rs:90`) |
  | `secrets.provider: sops` | `Command::new("sops")` / `op` (`core/resolver/template.rs:56,71`) |
  | `output_equivalence: !command` | `bash -c` (`core/task/output_hash.rs`) |

  Measured against the 1.21.0 binary, one verb per fresh fixture: only
  `forjar_plan` fired them, and it fired all three. **An agent asked to inspect
  an untrusted repository executed whatever that repository declared** — no flag,
  nothing to opt into.

  `core::unattended::sanitize_config` now strips those three keys before the MCP
  path plans, and `plan` stays `Effects::ReadOnly` because it genuinely does not
  change the fleet. The skip is disclosed, not silent: `PlanOutput` gains a TOTAL
  `unattended_skipped` (always present, possibly empty — an absent field and an
  empty list read the same to a careless consumer), and the existing `disclosure`
  prose composes both blind spots.

  The secrets path is fail-closed rather than merely non-executing: without an
  explicit refusal arm, the fallthrough would have read `FORJAR_SECRET_<KEY>` and
  resolved a DIFFERENT value under the same name — a plan computed against a
  secret nobody configured, reported as successful.

  **The CLI is unchanged.** `forjar plan` still probes, still runs
  `ambient_inputs`, still shells out to sops. That capability (#244) is why
  `plan` can tell stale from fresh; the defect was the unattended surface
  offering it to a caller who had not asked.

- **`apply --plan-file` never reached `check_operator_auth`** (#370).
  `apply_mode_exits` returns for `--plan-file` before `apply_execute`, whose
  first line is the authorization check. With `allowed_operators: [alice]` and a
  non-alice operator, measured on the 1.21.0 binary:

  ```
  $ forjar apply --yes                                        exit 1  not authorized
  $ forjar plan --out p.json                                  exit 0
  $ forjar apply --plan-file p.json --operator mallory --yes  exit 0  2 converged
  ```

  A plan file is unauthenticated — any user can write one — so the bypass needed
  no privilege and no forgery. The plan path now performs the same authorization
  the ordinary path does.

  Four other modes share the shape (`--check`, `--diff-only`, `--output-scripts`,
  `--refresh-only` also return before `apply_execute`). They are read-shaped and
  are NOT fixed here; the systematic gate-parity treatment is tracked on #370 for
  the next minor, because patching five modes by hand will miss the sixth.


## [1.21.0] — 2026-08-28

### Added

- **A task could not declare an input that is not a path, so an ambient change
  was reported as `unchanged` by every read verb** (#244). `staleness_reason`
  decides entirely from the DECLARED set, and until now the only declarable
  input was a PATH: `probe_resource` built `input_hash` from
  `hash_inputs(task_inputs)` alone, and `Resource` had no field that could
  carry anything else — an ambient input was not merely undetected, it was
  undeclarable. Measured on 1.13.2, a task reading an undeclared
  `ambient/fonts.txt` was applied, only that file was changed, and every read
  verb reported clean:

      plan   -> Plan: 0 to add, 0 to change, 0 to destroy, 1 unchanged.
      check  -> Check: 1 pass, 0 fail, 0 skip
      drift  -> No drift detected.
      apply  -> Apply complete: 0 converged, 1 unchanged.

  while `--force` changed the artifact's bytes. The motivating case is not
  exotic: a rasterizer calling `fontdb.load_system_fonts()`. There is no honest
  glob for the system font set, it changes when somebody runs
  `apt install fonts-*` or the CI runner AMI rolls, and every frame then renders
  with different glyph metrics while forjar reports `N pass, 0 fail`.
  Under-declaration converts "no build system" into "a build system that lies",
  which is harder to detect than having no cache at all.

  `ambient_inputs: [<shell command>]` folds each command's stdout into the SAME
  `input_hash` the probe and the lock already agree on, so `staleness_reason`
  needs no change and plan/check/drift/apply all become correct at once — they
  route through one probe. ONE function, `hash_declared_inputs`, is called by
  the probe AND by `record_io_hashes` AND by the executor's cache-skip; two
  compositions is how you get an eternal "inputs changed" pump, which is worse
  than the bug. With no `ambient_inputs` the hash is byte-identical to
  `hash_inputs`, so upgrading rebuilds nothing. A FAILING fingerprint command
  contributes a failure marker rather than being dropped — dropping it collapses
  the hash back to the file-only value and reports clean over a stale artifact,
  which is this exact bug reintroduced the moment the fingerprint breaks. stdout
  only: stderr routinely carries a pid or a timestamp, and hashing it would
  report "inputs changed" on every plan.

  Two costs, stated rather than hidden. One subprocess per ambient input per
  probe, on every plan/check/drift/apply — a cached fingerprint is a fingerprint
  that lies, so there is no cache. And `plan`, `check` and `drift` become able
  to run a user-declared command: they are read-only with respect to the FLEET,
  not with respect to the machine running them. This remains a DECLARATION and
  detects nothing nobody thought of; the three ways to catch an UNNAMED ambient
  read (fanotify, ptrace, LD_PRELOAD) are out of scope.

- **`apply` printed the same word, `converged`, for a change the operator asked
  for and for drift it silently repaired on the host** (#336). Those are
  different events: the second means something outside forjar modified a managed
  resource — the difference between a deploy and an intrusion, or between a
  deploy and a unit that keeps resetting itself. The information was never
  missing from the process; it was discarded at a function boundary one call
  frame above the printer. `check_pre_apply_drift` computed a `Vec<DriftFinding>`
  per machine, spent each finding on exactly two side effects (an `eprintln!`
  and a `ResourceStatus::Drifted` write) and returned `Result<(), String>`, so
  by the time `cmd_apply_scoped` reached `print_apply_summary` the only
  surviving facts about the run were three integers. Now:

      Apply complete: 3 converged (1 repaired drift), 12 unchanged.
        drift-repaired: [intel] dnsmasq-fleet-hosts — file state changed

  The `--json` half matters more. The `drift:` lines go to STDERR and the report
  to stdout, so `forjar apply --json` gave a machine consumer ZERO drift signal,
  and this fleet's nightly lanes are machine consumers. `summary` gains
  `drift_repaired_count` (always present, so a parser can branch on `> 0`) and
  `drift_repaired[]` with machine, resource and detail.

  The count is intersected with what the run actually converged: the gate leaves
  a resource excluded by `-r` / `--only-machine` / a tag filter, or one that
  failed, as `drifted` in the post-apply lock, and a claimed repair that did not
  happen is worse than silence because the operator then does not go and fix it.
  It counts RESOURCES, not findings — `detect_drift_full` emits one finding per
  observable, so a single tampered file yields both `content changed` and `file
  state changed`. At zero the summary line is byte-identical to 1.20.1's, which
  is load-bearing: two existing falsification tests assert on its exact text.

  Two deliberate blind spots, now written into
  `apply-summary-distinguishability-v1`. Under `--force` the drift gate returns
  early, so `drift_repaired` is always empty — running the detector there would
  add a transport round-trip per resource to the one path that exists to skip
  observation. And `src/cli/observe.rs::run_watch_apply` prints its own
  `Apply complete:` line from a path that never invokes the gate, so
  `--watch --auto-apply` words its summary differently; that divergence
  pre-dates this change.

- **`forjar store verify` — nothing could answer whether a store entry still
  held the bytes it recorded** (#236). Write `GOOD ARTIFACT BYTES` into
  `<entry>/content/out.mp4`, write meta, then overwrite the file with
  `CORRUPTED BYTES!!!!` leaving the recipe and inputs untouched. On 1.20.1
  `read_meta` returns a byte-identical struct, `store_path` returns the same
  address, and `store gc` and `store list` both report the entry present and
  valid. Bit rot, a partial write, an interrupted `atomic_move_to_store` or a
  manual edit were all invisible, because there was no recorded digest to
  compare against. `path::store_path` answers a different question — "has this
  recipe with these inputs already been built?" — and is deliberately untouched,
  since re-addressing it would move every entry already on disk. `StoreMeta` now
  carries `output_hash`, BLAKE3 over the entry's `content/` tree computed after
  the artifact lands, which answers "are these the bytes we produced?"; the new
  verb re-hashes and compares:

      forjar store verify
      forjar store verify --repair

  It exits non-zero on any failure, so it can be a cron or CI gate. Four
  verdicts: `ok`; `MISMATCH`, the bytes are not the recorded bytes; `unsealed`,
  written before schema 1.1 and so carrying no digest to be wrong about —
  reported, never counted as a failure; and `MALFORMED`, no readable `meta.yaml`
  or no `content/`, which IS a failure, because `write_meta` is part of every
  entry's creation and its absence means the entry was never finished.
  `--repair` removes only `MISMATCH` entries so the next build or cache pull
  re-creates them, and never touches an `unsealed` one — deleting data on the
  evidence of an older schema is the failure mode a repair flag has to avoid.
  `--json` carries `verified`, `unsealed`, `failed`, `repaired` and `results[]`.

  **What is sealed is narrower than what can be verified.** `execute_import` is
  the only production `write_meta` call site, so an import is the only path that
  seals an entry today; everything already on disk reports `unsealed` until it
  is rewritten. `cache_exec::verify_pulled_content` still checks a staging tree
  BEFORE the entry exists, so it would need the SENDER's `output_hash` — a
  cache-protocol change, not in this release, and neither is the
  `output_hash -> store_hash` dedup index the field also makes possible.
  `cmd_archive_unpack` writes a `FarManifest` where a `StoreMeta` belongs, so an
  unpacked archive verifies as `MALFORMED`: honest, in that it cannot be
  checked, and not yet right.

### Fixed

- **`FORJAR_BUDGET_DRY_RUN=1` did not prevent deletion; a `disk_budget` apply
  reclaimed ~1.5 TB during what was believed to be a preview (#334).** That
  variable is a variable of the GENERATED REAPER, evaluated on the target at the
  far end of a chain that strips it — `sudo bash <<'FORJAR_SUDO'` resets the
  environment and `ssh host bash` carries no `SendEnv`. forjar's own process
  never read it, so it could neither honour it nor report that it was ignoring
  it, and the reaper's `${FORJAR_BUDGET_DRY_RUN:-0}` fell through to its
  fail-dangerous default of deleting. Four changes:

  - The reaper now previews by default. Deleting requires
    `FORJAR_BUDGET_EXECUTE=1`, granted in exactly two places — the generated
    systemd unit and the pass `forjar apply` runs — mirroring the inversion
    `nas_archive` was given in #284. `FORJAR_BUDGET_DRY_RUN` still works, and
    still wins, so the documented variable stops being a lie.
  - Every pass names its mode (`mode=dry-run` / `mode=execute`) on its start and
    completion lines, the apply-time pass announces EXECUTE before invoking, and
    a preview no longer counts un-freed bytes into `reclaimed_bytes`, rewrites
    the drift-hashed heartbeat, or trips the anti-inertness `exit 1`.
  - `forjar apply` REFUSES when `FORJAR_BUDGET_DRY_RUN` is set and the scope
    holds a `disk_budget`, naming the two previews that do work. An ignored
    request is worse than a rejected one.
  - `forjar codegen --phase reaper` emits the reclaim pass alone — a preview
    that previews. `--phase apply` emits the INSTALLER, which grants the opt-in
    and re-elevates; the recipe documented in the CLI appendix has been
    corrected.

  ONE-TIME RE-CONVERGE: the reaper text changed, so `disk_budget_script_sha` and
  `hash_desired_state` change and every machine with a `disk_budget` re-applies
  exactly once. That is the property FALSIFY-DBG-013 pins, and is expected.

- **`default-features = false` was a no-op** (#237). `Cargo.toml` opened a
  `[features]` table that never defined a `default` key, so Cargo had nothing to
  subtract: `cargo tree --no-default-features` was byte-identical to the default
  tree. A consumer wanting `forjar::api` paid for an MCP server, two TLS stacks,
  a bundled SQLite and a multi-thread tokio runtime. There is now a real
  `default = ["cli"]` with `cli`, `db` and `tls` cuts, `[[bin]] forjar` carries
  `required-features = ["cli"]`, and the library tree drops from 370 crates to
  213. The default build is unchanged — `Cargo.lock` does not move and
  `cargo tree -e normal` on the default features is identical.

  Measured on the release as a whole, not on #237 in isolation: #237 alone cut
  360 to 191, and #228's `ureq` — which the registry transport needs and which
  is not feature-gated, because `src/core/store/registry_*.rs` is not — adds 22
  crates back to the trimmed tree. Both numbers are re-measured here rather than
  carried over from the branch, because a dependency count quoted from before a
  sibling change landed is the kind of figure this changelog exists to not
  publish.
- **CI ran none of the crate's 87 doctests** (#318). sovereign-ci's test job is
  hard-scoped to `cargo test --lib` and, with `use_nextest: true`, is executed by
  cargo-nextest, which cannot run doctests at all; `lockfile` compiles nothing and
  `examples-validate` selects one integration target. An uncompilable doctest was
  therefore invisible until the clean-room release gate, a release cycle later —
  which is exactly what happened to #315. A `doctests` job now runs
  `cargo test --locked --doc` on every PR and is wired into the required `gate`.
- **Nothing ever read a published release object back** (#325). v1.18.0 shipped
  carrying four `forjar-1.17.0-*.tar.gz` assets and a 10-line `SHA256SUMS` for six
  archives; it was repaired by hand and the same defect then reached v1.19.0,
  v1.20.0 and v1.20.1, because `nightly.yml` asserts only that every `v*` tag HAS
  a release, never that the release describes itself. New
  `scripts/release-object-audit.sh` checks four invariants over a release object —
  no assets from another version, a non-zero archive count, `SHA256SUMS` naming
  exactly this release's archives, and a `.sha256` sidecar per archive that agrees
  with `SHA256SUMS` — and a daily `release-audit` workflow runs it over every
  published release. `binary-release.yml`'s `checksums` job gained the
  version guard #324 added to the other producer, and now refreshes the sidecars
  it writes instead of leaving them naming clobbered bytes.

- **Three `.rs` files under `src/` were compiled by nothing, and one was
  compiled twice** (#292). rustc compiles only what a `mod`, a `#[path]` or an
  `include!` names, and nothing in this build or this test suite asserted that a
  file checked into `src/` is reachable from the crate root. A file that loses —
  or never gains — its declaration stops being type-checked, stops being linted,
  and if it holds tests they stop running, while still reading as source to
  every human and every external tool. The three, and what happened to each:

  - `src/cli/commands/status_args_ext.rs` survived 303 lines of not parsing as
    Rust at all — it begins mid-struct-body, and rustfmt rejects it with
    "visibility `pub` is not followed by an item". Orphaned output from a
    mechanical split; all 101 of its field names already exist verbatim in
    `status_args.rs`. Deleted.
  - `src/core/planner/tests_sat_deps_b.rs` is the one that cost something. Its
    `mod` line was never written, so its 10 assertions on unsat conflict-clause
    extraction, negative unit clauses, redundant clauses and serde — the
    SAT-solver share of the "134 tests" its commit message claimed — had never
    executed. Wired in, all 10 pass, so `sat_deps.rs` was right; that was luck,
    not evidence.
  - `src/core/planner/tests_proof_obligation.rs` was redundant rather than lost:
    its `classify` assertions are a subset of the 28 exhaustive ones in
    `tests_proof_cov.rs`, and its `label`/`is_safe` assertions are duplicated in
    `tests/falsification_proof_security.rs`. Deleted rather than wired in.

  `src/transport/tests_container_b.rs` and `tests_container_c.rs` were
  byte-identical and both declared, so eleven container-transport tests built
  and ran twice per `cargo test` while the count read as twenty-two. `_c` and
  its declaration are gone; `_b` keeps every test name.

  `tests/falsification_no_orphaned_source_files.rs` pins both properties by
  walking the tree rather than by listing the three files found today: every
  `.rs` under `src/` is named by a `mod`, a `#[path]` or an `include!` in its
  own directory (or in `<dir>.rs`, the 2018-edition parent form), and no two
  `.rs` files under `src/` or `tests/` are byte-identical. Over all 1354 tracked
  `.rs` files under `src/` it finds exactly those three, with zero false
  positives; a third test asserts the walk found over a thousand files, so a
  broken walk fails loudly instead of passing by measuring nothing. It is named
  in ci.yml's hand-listed integration targets, because nothing in this repo's CI
  runs `tests/*.rs` otherwise — a falsification test left unnamed there is green
  once on a developer's machine and never executed again, which is the same kind
  of artifact it checks for.

  **#292 is a sweep report and item 2 of it is deliberately left.** The 98.5%
  near-clones under `src/cli/` are a different problem — a ~200-field
  `StatusArgs { .. }` literal repeated across ~60 test files, which wants a
  `Default` impl and a rewrite of all of them, so the issue stays open. Its item
  4 needed no change: `.gitignore:26` has been `.claude/*` since before the
  commit that was analysed.

- **The contract-citation guard measured 77 of 211 citations and reported
  success** (#298). The 1.16.0 fix repaired the four contracts an audit had
  named by hand and added a CI resolver shaped around those same four cases, so
  the defect survived one level up — in the guard. `pv audit
  contracts/verb-surface-v1.yaml` printed `Falsification tests: 8` and `No audit
  findings` and exited 0 while seven of those eight cited code that does not
  exist: four named FILES that were never created, three named functions that
  exist nowhere. The corpus writes citations in four shapes (`path.rs`,
  `path.rs::fn`, `path.rs::mod::fn`, `path.rs mod::fn`) and
  `re.fullmatch(r"([\w./-]+\.rs)::(\w+)", ...)` accepts the second; the other
  three fell through a `continue` and were reported as "not resolvable" rather
  than "not resolved". Two further narrowings compounded it: the grep ran over
  `src tests benches` GLOBALLY, so a citation naming the WRONG FILE always
  passed, and only `falsification_tests[].test` was read, so 104 `enforced_by`
  and 12 `discharged_by` citations were never resolved at all.

  `tests/falsification_contract_citations_resolve.rs` states the invariant in
  Rust: every citation resolves to the exact item it names, IN THE FILE IT
  NAMES. Thirty-nine offenders on arrival — 14 whose cited file does not exist,
  25 whose function is not in the file cited — plus `verb-surface-v1.yaml`'s
  `qa_gate.check` naming three `--test` targets that had never existed, so the
  documented way to check that contract was `error: no test target named ...`.
  The boundary is written down because it is what will be argued about: only
  `falsification_tests[].test` and the `enforced_by` and `discharged_by` keys of
  `proof_obligations[]` are resolved, because those are the keys whose VALUE is
  a citation — a resolver that also walked the free prose in `description:`,
  `notes:` and `if_fails:` would land red on arrival and get weakened back into
  the vacuous pass it replaces. Citations were retargeted rather than deleted
  where the property they assert is genuinely enforced. The Python heredoc in
  `proofs.yml` is deleted rather than reimplemented — one resolver, in one
  dialect, in a place that runs it — and the Rust guard is named in ci.yml.

  A second pass then found one more shape the new resolver could not read: where
  a contract names several items under one path, `item_after` returned the first
  and stopped at the comma, so ten function names written as continuations were
  resolved by nothing. `items_after` continues over comma-separated bare
  identifiers under the same path. Verified by POISONING the corpus rather than
  by asserting the parser should cope — replacing a cited function with a name
  present nowhere in the tree gives `7 passed; 0 failed` before and `6 passed; 1
  FAILED` after.

  **Building from source: `cargo check` can now fail where it did not.**
  `build.rs` called `verify_bindings`, which reads `status:` and opens no
  contract file — which is how a binding for an equation no contract defines
  counted toward "43/43 bound". `verify_binding_equations` resolves the other
  half and fails the build naming the binding and the contract that does not
  define it. One binding was in that state: it claimed `receipt_deletion`, an
  equation `apply-receipt-v1.yaml` has never declared.

  **Still open, and stated here because over-reporting is this issue's own
  subject.** The issue's fix item 1 — make `pv audit` resolve its citations, so
  a falsifier naming a nonexistent function is a finding — is NOT done here, and
  is not a change to this repo: it is a change to aprender-contracts. `pv audit`
  still counts declarations without resolving one, so it would report `No audit
  findings` over the corpus this entry opens with exactly as it did then. The
  corpus is repaired and the invariant is now held by a Rust test run from
  `cargo test`; the instrument the issue named is not. Second, the measured
  citation set went from 77 to 211, but
  `the_parser_reads_every_citation_shape_the_corpus_uses` claims a totality it
  does not have: its ten cases are hand-written literals, not derived from the
  corpus, and none of them was a comma list — which is why it stayed green
  throughout while the parser was blind to a shape the corpus uses on ten lines.
  Deriving those cases from the corpus is the honest fix and is its own change.

- **Narrowing `lifecycle.ignore_drift` widened it to everything** (#335).
  `ignore_drift` is a FIELD LIST in the schema; the engine read it as
  `!lifecycle.ignore_drift.is_empty()`. So `ignore_drift: ["mode"]` — written to
  tolerate a mode change while still catching content tampering — silently
  disabled content, owner, group, existence and image drift as well, across
  `forjar drift`, `apply --tripwire` and the pull agent. The narrowest thing an
  operator could write was the broadest exemption forjar can express, and a typo
  (`["modes"]`) was that same skip-all by the same mechanism. Nothing rejected
  either form: `known_fields.rs` knew the KEY and no validator ever looked at
  the values, so `forjar validate` printed a clean verdict over a declaration
  that meant the opposite of what it said. Reproduced end to end on the real
  binary: apply converges a file carrying `ignore_drift: [content]`, the bytes
  are changed on disk, and `forjar drift` prints "No drift detected." The
  example we ship, `examples/cookbook/33-lifecycle.yaml`, taught exactly that
  shape under a comment promising it only ignored content. #333 made tasks
  convergeable, which widens the population of resources reaching for this
  opt-out, so the cost of it meaning more than it says was growing.

  `["*"]` is now the only honoured value and the only accepted one. A narrowed
  list is REFUSED at config validation with a message naming the offending
  tokens, and the engine asks `LifecycleRules::suppresses_all_drift` instead of
  collapsing a list to a boolean, so a narrowed list that still reaches the
  engine by any route means "keep looking", which is the safe direction for a
  tripwire.

  **This ships two of the three things the issue asked for.** The narrowed form
  is refused, and a typo falls out of that refusal rather than becoming a silent
  skip-all. The field list is NOT honoured, and that is not a deferral for
  convenience: `ResourceLock.observed` is one opaque digest of the state query's
  output, so there is no representation in which `mode` changed and `content`
  did not, and nothing for a field list to select over. Honouring it needs a
  per-field observation in the lock (a schema change, with the migration
  treatment `StoreMeta` just got) and state queries that emit parseable fields
  rather than a digest — which each resource type decides for itself, so it is a
  change per resource type, not one central change. Split to **#360**, which is
  where the remaining work is tracked — but the validation error quotes
  `forjar#335`, not #360, and explains what forjar would otherwise have done
  rather than claiming the declaration is merely illegal. #360 appears nowhere
  in the binary; #335 is the number to search for if you hit the error.

  **Breaking, deliberately.** A config carrying `ignore_drift: [content]`
  validated yesterday and hard-fails today, on validate, plan and apply alike,
  and the error names the one-token edit. That includes a list supplied by a
  RECIPE, which this change on its own would have let through: recipes expanded
  after `validate_config`, so the refusal could not see them. #357, in this same
  release, validates the expanded config too, so a recipe-supplied narrowed list
  is refused at load — naming the expanded id (`recipe_id/foo`) — rather than
  reaching apply. `the_narrowed_form_is_refused_when_supplied_by_a_recipe` is
  the test that pins it. So for a recipe the upgrade symptom is a config that
  will not load, not a one-time drift report.

- **Only the human was told the plan had a blind spot** (#342). The disclosure
  1.20.0 added landed for the TTY rendering ONLY; `plan --json` and the
  MCP/HTTP/verb `plan` kept presenting a lock diff as the state of the world. It
  had been implemented as a side-effecting printer rather than as a value:
  `print_scope_disclosure` formatted the sentence and immediately `println!`d
  it, returning `()`, so the only way to consume it was to be INSIDE
  `print_plan` — the JSON arm structurally could not wire it, and
  `mcp::handlers::PlanHandler` had nothing to attach to `PlanOutput`.
  `plan-declares-its-quantifier-v1`'s equation `discloses(plan_output) ⟺
  unconsulted(locks) > 0` is not qualified to the TTY rendering, so on two of
  three shipped surfaces the left side was false while `unconsulted > 0`. And it
  inverted the issue's own threat model: #342's motivating incident is
  machine-driven — a nightly lane parsing forjar output, quoting a "52 changes"
  figure from the blind command — so the consumers that cannot NOTICE a missing
  disclosure, a CI parser or an MCP agent reading `to_update: 0`, were exactly
  the ones still being handed the undisclosed diff.

  `print_helpers::scope_disclosure` now returns `Option<String>` and
  `print_scope_disclosure` is three lines over it, so `print_plan`'s signature
  and the TTY text are byte-identical. `plan --json` and `PlanOutput` — shared
  by `forjar verb call plan`, MCP stdio and HTTP through `verb/registry.rs`, so
  this is one missing value across three surfaces, not three bugs — now carry
  `"lock_relative": true` and `"unconsulted_observations": N` unconditionally,
  and `"disclosure"` only when `N > 0`. The split is deliberate: suppressing the
  prose at zero is about OPERATOR ATTENTION, since an unconditional banner is
  noise and noise is how a warning stops being read, while the COUNT is total so
  that a parser can tell `unconsulted_observations: 0` ("nothing observed") from
  an absent key ("older binary"). The MCP handler counts over the locks it
  planned over, the same convention `load_machine_locks` uses on the CLI, and
  reaches the counter through named shims rather than a second implementation
  that could drift. `docs/mcp-schema.json` is regenerated — it was stale at
  `"version": "0.1.0"`, so the diff is much larger than the three new fields;
  leaving a published schema that far behind reproduces this issue one level up.
  RFC steps 2-5 are out of scope and the issue stays open for them.

- **A `.crates.toml` that cargo already rejects was merged into, and forjar
  reported converged** (#345). 1.20.1 made `_fj_register` entry-aware so forjar
  no longer SCRAMBLES `$CARGO_HOME/.crates.toml`. That closed the half forjar
  caused; it did not close the half the issue said mattered most — the
  read-back. A correct merge INTO wreckage is still wreckage, and every host
  that ran a pre-1.20.1 forjar has a file cargo rejects in whole for one bad
  entry. `mv -f` cannot fail on content, so `_fj_register` returned 0, the
  package resource reported CONVERGED, `cargo install --list` went on naming
  nothing, and `package_check` read that empty list and said `missing:<crate>` —
  the exact symptom on intel, where sixteen CI runners share one `$HOME`.
  `_fj_register` now gates the commit on `_fj_crates_ok`, which copies the
  candidate into a throwaway `CARGO_HOME` and runs `cargo install --list`
  against it. Ask CARGO, not a TOML library: cargo is the only consumer that
  matters and it is the parser that rejected the file. On refusal the temp file
  is removed, the destination is left byte-identical, the operator is told which
  file and whether it was already broken before this run, and `return 1` FAILS
  the resource instead of lying about it. The probe costs 0.015s per registered
  crate, needs no network, and is fail-open on absent cargo, failed `mktemp` and
  failed `cp`, so a broken `/tmp` cannot wedge every install on a host.

  **Behaviour change, deliberately.** A machine whose `.crates.toml` is already
  wreckage now fails its cargo package resources loudly instead of appending to
  a file cargo cannot read. The fix is to repair or move that file aside, not to
  revert this. On the cache-hit path the binaries are installed before
  registration is refused, so such a host ends up with working binaries cargo
  does not know about — and the check then honestly reports them missing.
  Concurrency is untouched and out of scope: sixteen runners sharing one `$HOME`
  can still lose an entry through read-merge-mv (#331, #320).

  **The first version of that gate made every `provider: cargo` apply script
  unrunnable, and every gate this repo runs was green over it.** Nothing
  shipped: it was introduced and removed inside this release, both commits on
  the 1.21.0 integration branch, so there is no published version that cannot
  install a cargo package. What is worth stating is how it got that far.
  `_fj_crates_ok` cleaned up its throwaway `CARGO_HOME` with `rm -rf "$_vh"`.
  bashrs rates SEC011 — missing validation before `rm -rf` — at Error severity,
  `transport::validate_before_exec` refuses any script carrying an Error
  diagnostic, and `strip_data_payloads` whitelists only `$_STAGING`,
  `$_CACHE_DIR` and `$_CARGO_BIN`, so nothing exempted the probe's temp
  variable. Every `provider: cargo, state: present` apply script was REJECTED
  before execution: `forjar apply` on a cargo package died with an I8 violation
  and installed nothing, while the same config on origin/main ran normally — and
  cargo is the provider forjar dogfoods for its whole stack-tool fleet. The
  guard now satisfies the rule rather than suppressing it, chosen against the
  real linter (bashrs 6.67.0) rather than by guesswork:

  | form | bashrs |
  |---|---|
  | `rm -rf "$_vh"` | SEC011 error |
  | `_fj_rmtmp() { ... rm -rf "$1"; }` | SEC011 error (positional) |
  | `[ -n "$_vh" ] && rm -rf "$_vh"` | 0 errors |
  | `if [ -n "$_vh" ]; then rm -rf "$_vh"; fi` | 0 errors — taken |

  The `if` form over the `&&` form because `&&` yields a non-zero status when
  the guard is false, which would trip `set -e` at a site whose whole purpose is
  to fail open. Widening the strip whitelist was the other option and is worse:
  it would hide the check instead of answering it.

  **And the reason every gate was green: nothing in this repo pushed a GENERATED
  script through the gate that runs before execution.** `cargo test`, `cargo
  clippy` and #345's own falsification test all passed while the resource could
  not run at all. `src/transport/tests_generated_scripts_lint.rs` closes that —
  it walks a table of resources and asserts that every generated apply, check
  and state_query script survives `validate_before_exec`. It calls
  `validate_before_exec`, not `purifier::validate_script`, because the property
  that must hold is the COMPOSITION: `strip_data_payloads` runs first, and this
  regression was precisely that the strip did not cover the probe's variable. It
  carries a denominator test so a corpus that shrinks to nothing cannot read as
  a pass. With the guard reverted and the test kept,
  `every_generated_apply_script_survives_the_i8_gate` fails naming the one
  script that broke while check and state_query stay green. Found by adversarial
  review of the first commit, not by the test suite. The same pre-execution gate
  is the subject of #350 below, which is the other way forjar rejected its own
  shell in this release; that one is not covered by this corpus, because no row
  in it carries a config value with an apostrophe.

- **A `cron` resource with no `owner:` installs into ROOT's crontab, and its
  check read the invoking user's** (#348). The resource was correctly installed
  and permanently unconvergeable, and every dependent was skipped. Measured on
  paiml's intel:

      $ crontab -l | grep -c ci-image-rebuild
      0                                   <- what the check looked at
      $ sudo crontab -l | grep rebuild.sh
      30 3 * * * bash .../rebuild.sh      <- where the apply had put it

      JIDOKA: intel/ci-image-rebuild failed - dependents will be skipped:
        apply exited 0 but the host does not report the declared state
        (check exit 1)

  `check_script`, `apply_script` and `state_query_script` each re-derived their
  crontab command independently, and only the apply carried the `SUDO=""` /
  `[ "$(id -u)" -ne 0 ] && SUDO="sudo"` preamble. They agreed on the owner
  (`root`); they disagreed on the PRIVILEGE. Reading another user's crontab is
  exactly as privileged as writing it — `crontab -u <user>` refuses EVERY
  non-root caller, even for the caller's own username — and `2>/dev/null`
  swallowed that refusal, so `grep -qF` read an empty stream and exited 1. The
  check could not distinguish "the job is not installed" from "I was not allowed
  to look", and asserted the first. The same omission in `state_query_script` is
  the more expensive half: the observable recorded `cron=MISSING:<name>` for a
  job that exists, so the lock stored "absent" as the OBSERVED state and drift
  was wrong in the same direction.

  One function decides now — `crontab_user()` for the identity, `SUDO_PREAMBLE`
  for the privilege — and all three call sites delegate. The apply's emitted
  bytes are unchanged, so no apply behaviour and no apply-side script hash
  moves. **One-time re-converge**, on the read side: the state query now carries
  the preamble too, so on a host where the read was previously refused the
  recorded observable moves from `cron=MISSING:<name>` to what `grep -A1`
  actually captures — the `# forjar:<name>` marker and the `# forjar-cmd:<name>`
  line after it. Not the schedule line itself: `apply_script` writes marker,
  cmd_marker, then the entry, so one line of trailing context stops short of the
  job — so the observable still does not contain the schedule or the command,
  and cron drift is blind to a job being edited in place. That is **#362**, filed
  from this paragraph: both captured lines are constant functions of the resource
  name, so the digest is identical for every possible schedule under a given
  name. #348 made the read reach the right crontab; it did not make it look at
  the job. Every cron resource that was being observed as absent
  while installed therefore reports drift once and then settles — the same shape
  #349 records below. `CRONTAB_CHECK_GUARD` is the second half and is not
  optional: `crontab -l` exits 1 for BOTH "no crontab for user" and EPERM, so on
  a host with no passwordless sudo the false `missing:` would simply move one
  step later. The guard takes the honest signal BEFORE the read and exits 2,
  which `cli::check` maps to SKIP and `output_verify` treats as neither
  converged nor diverged. **Reporting change:** a host without passwordless sudo
  moves from a false `missing:`/FAIL to SKIP, so anyone counting cron resources
  as failing will see that count move. It cannot hang — `stdin_isolation` gives
  the whole script `< /dev/null`, ssh uses `BatchMode=yes` with no `-t`, and
  `sudo -n` never prompts. The docs had already promised this and the code never
  did: 03-resources.md's lint table said "`$SUDO` in crontab read/write" while
  the read half did not exist.

- **`sudo: true` governed the apply and neither of the two read paths, so a
  file on any root-only path reported `missing:` forever** (#349). Measured on
  paiml intel: `toolchain-audit-rule` wrote
  `/etc/audit/rules.d/50-cargo-bin.rules` correctly, apply exited 0, and the
  check then failed with `missing:file`. `/etc/audit` is `drwxr-x--- root root`
  on stock Debian/Ubuntu, so the unprivileged `test -f` could not TRAVERSE to
  it — DAC denied the directory, not the file. `sudo` is a property of the
  RESOURCE and `dispatch.rs` treated it as a property of the APPLY PHASE: there
  is one privilege resolver and exactly one of its three sibling entry points
  called it. So the check did not answer a weaker version of the apply's
  question, it answered a DIFFERENT one — the apply asked "is there a file at P,
  as root?" and the check asked "is there a file at P, as noah?", and under a
  mode-0750 root-owned parent those answers differ permanently. The failure is
  then fed forward: `post_apply_failure` records the resource Failed and jidoka
  skips every dependent, which in the reported case were the readback and the
  `augenrules --load` that arm kernel auditing — a privilege bug in the READ
  path disabled a security control by refusing to run the steps that enable it.
  `state_query_script` was the same defect with a quieter symptom: `live_hash`
  and `observed` recorded the digest of the literal string `MISSING` for a file
  that was there.

  The resolver is renamed `in_declared_privilege_context` and called by all
  three entry points; its body is byte-identical, so no existing `sudo: true`
  apply re-converges. **One-time re-converge** in two places: `live_hash` for a
  `sudo: true` resource on a root-only path changes from the digest of `MISSING`
  to the real one, and `disk_budget` folds all three scripts into its
  desired-state hash.

  **This changes a failure mode on real fleets, and not only where apply was
  already broken.** The wrapper is `sudo bash <<'FORJAR_SUDO'` with no `-n`
  (`src/core/codegen/dispatch.rs`), and `sudo` overloads exit 1 for its own auth
  failures. So on a host where sudo needs a password, an operator who runs
  `apply` interactively, where sudo can prompt on the terminal, but runs `drift`
  or `check` from a systemd timer with no TTY, now gets a hard failure on every
  `sudo: true` resource whose path an unprivileged check could previously read
  perfectly well — and the check reports "diverged" rather than "could not
  observe", because sudo's exit code does not distinguish them. That is wider
  than the scope recorded when the fix landed, which put the regressing set at
  exactly the hosts where apply was already broken for that resource; that holds
  only where apply and the read verbs run in the same context, and the
  interactive-apply / TTY-less-timer split is the case it misses. Papering over
  it with `sudo -n` and a fallback to the unprivileged probe would reintroduce
  the two-contexts ambiguity this removes. Not a complete fix for the class
  either: resources that decide privilege internally and ignore the field are
  untouched — `network.rs` elevates its apply unconditionally while its check
  runs `ufw status` unelevated regardless — which is the same shape one level
  down and belongs with #348's sweep of per-resource defaults.

- **forjar's own I8 gate rejected the shell forjar generates: any generated
  script carrying a config value with an apostrophe was refused before it
  reached a host** (#350). The everyday way to hit it was the
  `unobservable:no-completion-check:` sentinel a task with no `completion_check`
  gets. Measured:

      DRIFTED: ci-budget-activation (transport error: I8 violation —
        script failed bashrs validation: bashrs lint errors:
        [error] SC2075: Escaping a single quote in single quotes won't work.

  So instead of a clean "this resource is unobservable" report, the resource
  reported ERROR and the whole drift run degraded. The issue's diagnosis —
  "`sh_squote` is not applied here" — is wrong; it IS applied, and the `'\''` in
  the pasted script is the escaper's output. `sh_squote` rendered an embedded
  quote as `'\''`, the familiar POSIX close/escape/reopen and correct shell, but
  forjar lints every script it generates with bashrs before executing it, and
  bashrs' SC2075 is a line-scoped regex (`'[^']*\'[^']*'`) with no quote-state
  tracking: it matches the CORRECT idiom because it cannot tell it from the
  genuine error `echo 'can\'t'`. This was never about the sentinel — output
  artifact paths, package names, mount labels and cron commands all carry
  apostrophes, and the FJ-154 injection-hardening tests construct exactly such
  values and pinned the `'\''` output, so the hardening and the I8 gate were in
  direct contradiction. Fixed at the one escaper: `sh_squote` now emits
  `'"'"'`. `'a'\''b'` and `'a'"'"'b'` are the same POSIX word — the shell cannot
  tell them apart, a line-scoped linter can, and `'"'"'` is the form SC2075's
  own message recommends. That immunises all 262 call sites at once instead of
  adding a per-call-site dodge. This is the second defect at that gate in this
  release — #345 above is the other, from the opposite side — and the corpus
  test that one added, `src/transport/tests_generated_scripts_lint.rs`, does not
  cover this one: no row in it carries a config value with an apostrophe, so
  nothing there generates the idiom SC2075 rejects.

  **The second half: the sentinel named a command that was never run.**
  `sh_squote` STRIPS control characters — right for a shell word, wrong for a
  message whose whole job is to name a command back to a human. `set -eu` plus
  `sudo systemctl daemon-reload` was welded into `set -eusudo systemctl
  daemon-reload`. `render_command_inline` now renders the line breaks as `\n`
  instead of dropping them, and the sentinel is emitted with `printf '%s\n'`
  rather than `echo`. That second part is NOT cosmetic: dash, the default
  `/bin/sh` on Debian, has the XSI `echo` that expands backslash escapes, and
  the sentinel's stdout is what drift HASHES — with `echo`, the observable's
  bytes would differ between a bash target and a dash target and manufacture
  drift from nothing. Verified in the test: the same script under `sh` and
  `bash` produces byte-identical output with `printf` and diverges with `echo`.

  Blast radius. 25 inline assertions pinned the literal `'\''`; all were
  assertion text, no logic. Derivation script text is hashed, so a derivation
  embedding a value with an apostrophe rebuilds once. State and drift hashes are
  of query STDOUT, not script text, and both idioms print identical bytes, so
  the escaper change causes no drift churn. The sentinel change does alter
  stdout for multi-line commands, so those tasks report drift once; today they
  report ERROR and no drift verdict at all. Three hand-rolled copies of the old
  idiom were folded in so the invariant cannot drift back: `copia::shell_quote`
  delegates to `sh_squote` outright, while `wasm_bundle`'s inline content and
  `sandbox_exec`'s plan text switch idiom in place and deliberately do NOT call
  it, because they embed multi-line text whose newlines must survive.

- **A recipe's resources were validated by nothing** (#357). `load_config`
  validated, and only then expanded. `expand_recipes` runs after the
  `validate_config` call, so every resource a recipe supplied reached `plan` and
  `apply` having been checked by nothing at all. `includes` were given the
  opposite order deliberately — FJ-254 moved `merge_includes` ABOVE the
  validation call for exactly this reason — and recipes were simply never moved
  with them:

      includes:   merged at :284, validated at :289   OK
      recipes:    validated at :289, expanded at :300  <- never seen

  It is not a narrow hole. `validate_config` is where forjar's whole config-time
  contract lives, so the contract held only for authors who did not use recipes,
  and recipes are the mechanism forjar documents for fleet reuse — which makes
  the most widely deployed resources the least checked. The recipes chapter of
  the book tells the reader expansion begins with "Config YAML is parsed and
  validated", which was true of the config and false of the recipe. Fixed by
  validating AGAIN over the expanded config rather than by moving the call: the
  first pass reports errors in the file the user is editing, in the ids the user
  typed, and the second reports what the machine would actually converge, in the
  expanded ids (`recipe_id/foo`), so the id in the message is the id in the
  plan. A shared `render_validation_errors` keeps the two from drifting in how
  they report. The clean-recipe control test guards the obvious over-correction:
  a second pass that rejected legitimate expansion output — namespaced ids,
  resolved `{{inputs.*}}` templates — would make every recipe unusable, which is
  worse than the hole it closes.

  **Closing that hole immediately failed two examples we ship, and the examples
  were right.** `examples/dogfood-renacer.yaml` and
  `dogfood-sovereign-stack.yaml` were refused with `resource
  'observability/obs-grafana-data': invalid owner '472' (expected Unix username
  like 'root' or 'www-data')`. Grafana runs as uid 472 and that account has no
  passwd entry on the host, which is the normal case for a directory
  bind-mounted into a container, so `owner: 472` is the only way to express the
  ownership that makes the mount usable — and forjar already emits `chown 472
  /path` for it (`src/resources/file.rs:59`), which works. `is_valid_unix_name`
  required `^[a-z_][a-z0-9_-]*$`, so the correct config was unwritable. Both
  examples have carried `owner: 472` since they were written and both passed
  `forjar validate` every time, because their resources come from a recipe and
  recipes were never validated: the over-strict rule and the thing hiding it
  were the same defect, which is why they are fixed together.
  `is_valid_unix_name` now also accepts a bare numeric id, and the relaxation is
  bounded and pinned as such — `owner: "4x7;rm -rf /"` is still a validation
  error, because "accept a number" and "accept anything" are indistinguishable
  from a green suite otherwise. No example YAML was edited to make a test pass.

  **Breaking, and the one to read before upgrading a fleet.** Every rule in
  `validate_config` applies to a recipe's resources for the first time, and
  `load_config` returns `Err`, so a recipe that violates any of them turns a
  config that loaded yesterday into a hard failure on `validate`, `plan` AND
  `apply`. Two of the examples this project ships were in that state and had
  passed `forjar validate` every time. #335, in this same release, is the
  amplifier: a narrowed `lifecycle.ignore_drift` became a validation error, and
  a recipe-supplied one was previously seen by nothing, so a config can break on
  the pair where neither alone would have touched it. `forjar validate` is the
  cheap preview and reports the same errors the plan would; ids in the
  post-expansion pass are the expanded ones (`recipe_id/foo`), which is what the
  plan carries rather than what the recipe file says.

### Changed

- **`forjar cache verify` was comparing against the wrong thing, and has been
  for as long as it has shipped** (Refs #236). It re-hashed `<entry>/content`
  with `tripwire::hash_directory` and compared the result to the entry's
  DIRECTORY NAME. But an entry written by `forjar store-import` is addressed
  with `provider_exec::hash_staging_dir` — a different preimage under a
  different domain tag. So `cache verify` reported **100% failure on any store
  built by an import**, while a conda entry (also `hash_directory`) passed.
  Three addressing schemes coexisted with no field saying which one an entry
  carried.

  It now compares against `meta.output_hash`, the digest the entry itself
  recorded. **This is a visible change to an existing exit code**: a CI job that
  has been red-always against an import-built store goes green, and entries
  written before schema 1.1 report `unsealed` rather than a false mismatch. The
  JSON keys (`verified`, `failed`, `results[].hash|valid|expected|actual`) are
  unchanged.

- **`meta.yaml` schema 1.0 → 1.1** (Refs #236), adding `output_hash` and
  `addressing`. Both carry `#[serde(default)]`, so **every schema-1.0
  `meta.yaml` already on disk still loads** — pinned by
  `a_schema_1_0_entry_still_loads_and_reports_unsealed`, which is measurably red
  without the default on `addressing`. Such entries report `unsealed`: there is
  no recorded digest for them to be wrong about, and calling that corruption
  would make `--repair` delete good data.

  Note what was NOT done. The issue proposed promoting
  `provider_exec::hash_staging_dir` to the canonical content hasher; that is
  declined. Its walker does `std::fs::read(&path)` — it slurps each whole file
  into RAM, which would OOM on the 149.9 GiB mp4 store this issue exists for.
  `tripwire::hash_directory` streams, already skips symlinks, already sorts
  children, and is already what every verification site calls.

- **`forjar build --push` no longer shells out to `curl`** (Refs #228). Every
  registry verb — HEAD, POST, PUT and the chunked PATCH — is now an in-process
  `ureq` call through the new `core::store::registry_http` transport.

  `curl` was an **undeclared runtime dependency**: nothing in `Cargo.toml` or
  the docs said you needed it, and on a host without it the first HEAD died as
  `No such file or directory (os error 2)`. 1.12.6 (#224) made that message
  actionable; this removes the dependency it was reporting.

  **ureq, not reqwest.** `src/core` contains zero `async fn` while the MCP path
  runs a live tokio runtime, and `reqwest::blocking` panics when called from
  inside an async context. The 1.12.6 note suggesting reqwest because the crate
  "already compiles" it has been corrected in place.

  **Operators with a private-CA registry, read this.** curl validated TLS
  against the OS trust store. ureq's default is a bundled Mozilla root set, so
  the agent is built with the `platform-verifier` feature and
  `RootCerts::PlatformVerifier` to keep validating against the platform store.
  A push to a registry fronted by a corporate or internal CA behaves as it did
  on 1.20.1.

  The two load-bearing gates were carried across as explicit checks on the
  response rather than as curl flags, and are now pinned behaviourally against
  a live loopback registry in
  `tests/falsification_registry_push_needs_no_curl.rs`:

  - **Refs #154** — a push is judged by the registry's status, not by whether
    the request completed. The guard used to be `--fail-with-body`; it is now a
    2xx gate plus the registry's own error body quoted into the message.
  - **Refs #210** — only `202 Accepted` opens an upload session. ureq follows up
    to 10 redirects by default, so the agent sets `max_redirects(0)`. Without
    it, `docker.io`'s 301 to its marketing site is followed, the client sees a
    2xx, and the blob is PUT at a web page — measured: with redirects left on,
    that test reports a successful push against a decoy.

  Two side effects worth knowing about:

  - The four in-process-registry tests in `tests_registry_push_net.rs` were
    permanently `#[ignore]`d because curl honors an ambient `HTTP(S)_PROXY` even
    for `127.0.0.1`. The proxy is configured per agent now and disabled for
    loopback, so all four run. One of them,
    `chunked_push_succeeds_even_on_http_500_because_curl_silent`, asserted that
    an HTTP 500 was a **successful** push — the exact inverse of #154. It had
    been false since `--fail-with-body` landed; nothing ran it. It is now
    `chunked_push_fails_on_http_500`.
  - The chunked PATCH used `curl -r <range> --data-binary @file`. `-r` is a
    download-side flag, so every chunk uploaded the **whole blob**. Each PATCH
    now streams its own byte range and declares its own `Content-Length`.

  The `head_check_command` / `upload_initiate_command` /
  `upload_complete_command` / `manifest_put_command` doc-string builders are
  gone: they returned curl command lines that describe nothing this code does
  any more.

- **`forjar build` no longer pulls the artifact back with `scp`** (Refs #290).
  The Sovereign AI Stack ships copia as the rsync replacement, and pulling one
  cross-compiled binary back from a build host is squarely copia's domain —
  `copia sync host:path dest` works today and requires NOTHING on the remote,
  because it streams over `ssh host "cat ..."`. Unlike rclone (cloud backends)
  and curl (HTTP), there was no out-of-domain argument here; scp was simply the
  tool reached for first when FJ-33 was written, before the sovereignty policy
  was anything but prose. #291 turned that prose into
  `src/resources/sync_tools.rs` and recorded this call site as
  `Justification::Debt("paiml/forjar#290")`, which made the debt visible without
  paying it — and a standing exception nobody has to remove is how a debt
  becomes permanent. The ledger row goes with the call site, and the partition
  tests make the two edits indivisible: delete the row alone and
  `every_external_sync_binary_is_justified` fails, rewrite the invocation alone
  and `the_partition_has_no_stale_entries` fails.

  **Behaviour change.** copia becomes a runtime dependency of the `build`
  resource on the DEPLOY machine. scp ships with essentially every openssh
  install; copia does not. Hosts already carrying `stack-tool-copia` are fine,
  anything else must add it before this lands. The preflight refuses with
  `cargo install copia --features cli` before touching the filesystem —
  deliberately before `mkdir -p`, so an operator does not get a half-made
  destination and then a message about a missing binary, in that order. Same
  shape as `nas_archive`'s mover preflight.

  Two properties are transitively rather than locally guaranteed now, and are
  worth knowing. copia's remote pull invokes plain `ssh <host> "cat ..."` with
  no `-o BatchMode=yes -o ConnectTimeout=10`, where scp had both — Phase 1
  already ssh'es with them and would fail first, so a run that reaches Phase 2
  has proven key auth, but the guarantee now lives in Phase 1. And copia has no
  delta transfer for remote paths and buffers the artifact in memory, which is
  correct for ONE freshly-built binary and must not become the pattern for
  trees; the call site says so.

  The remote spec is unchanged — copia's `FileLocation::parse` splits
  `host:path` on the first colon exactly as scp does, so FJ-154's escaping story
  (validated host from `is_valid_host`, `sh_squote`d artifact path) is preserved
  as a property. Its emitted bytes are not: #350, in this same release, changed
  what `sh_squote` renders an embedded quote as, from `'\''` to `'"'"'`. Same
  POSIX word, different script text.
  `chmod +x` is now REQUIRED rather than defensive, because copia writes with
  default permissions. The falsification test EXECUTES the generated shell
  against stub `ssh`, `copia` and `scp` on PATH, where the scp stub touches a
  sentinel: a `script.contains("copia")` assertion cannot tell calling copia
  apart from calling scp with the word copia in a comment.


## [1.20.1] — 2026-08-26

**The `.crates.toml` merge corrupted multi-line entries, and cargo rejects the
whole file for one bad entry.**

`_fj_register` merged the staging `.crates.toml` into `$CARGO_HOME`'s line by
line. cargo writes MULTI-LINE arrays for any crate installing more than one
binary, and the merge did not know that. It broke in both directions:

| | |
|---|---|
| `head -1` on the **source** | took only `"kani-verifier ..." = [` and dropped the array body and its `]` |
| `grep -v "^\"$_key "` on the **destination** | removed only the KEY line of the entry being replaced, orphaning its body mid-file |

The comment above it stated the false premise outright — *".crates.toml is
`[v1]` followed by one line per install"* — so the bug was written down as the
design.

Both fired on the paiml fleet from a single apply, leaving:

```toml
"cross 0.2.5 (...)" = [
    "cross",
    "cross-util",
]
    "cargo-kani",      <- orphaned body, no key
    "kani",
]
...
"kani-verifier 0.67.0 (...)" = [      <- key 16 lines later, never closed
```

cargo refuses the entire file for one malformed entry, so `cargo install
--list` returned **nothing** on a host whose `$HOME` is shared by sixteen CI
runners. Every `package` resource then failed its check with `missing:<tool>`
while every binary was present and runnable — silent in the worst way, because
the binaries keep working until something asks cargo. It also re-corrupted on
**every** apply, so the machine could not be converged at all.

awk now tracks the array, so an entry is dropped and appended whole. Still no
TOML parser — this is generated POSIX shell for hosts that may lack python —
but awk is entry-aware, which is the property that was missing.

The test **executes the generated shell** over a fixture rather than asserting
on its text, and is falsified by restoring the old merge.

### If you were affected

A `.crates.toml` corrupted by an earlier version is not repaired automatically.
`cargo install --list` failing with `invalid TOML found for metadata` is the
symptom; the file needs its orphaned array fragments removed and any truncated
entry closed. Binaries in `$CARGO_HOME/bin` are unaffected throughout.


## [1.20.0] — 2026-08-26

**`plan` now states the quantifier its report ranges over.**

`plan` compares the config to the LOCK. `drift` compares the lock to the HOST.
Both are correct for the question they answer, and they disagree about the same
machine — measured on the paiml fleet:

```
intel  plan  (lock-relative):  0 to add, 52 to change, 0 to destroy, 83 unchanged
intel  drift (host-relative):  Drift detected: 28 resource(s)
```

Neither number contains the other. In a sandbox the gap is starker: mutate a
managed file on the target and `drift` reports two findings while `plan` prints
`no changes / 1 unchanged`.

The defect was never that plan is lock-relative — that is its job, and making it
contact machines would make it slow and network-dependent. The defect was that
plan presented a lock diff **as the state of the world**. `0 to change` reads as
"nothing is wrong" when it means "nothing in the lock disagrees with the config".

Plans now carry:

```
This plan is lock-relative: it compares the config to the lock, and did not
contact any machine. 134 locked resource(s) carry state observed on a
target that this plan did not consult — run `forjar drift` for what the machines
actually hold.
```

Three properties, each deliberate:

- **Printed on a clean plan too.** The dangerous case is the one where plan has
  nothing to report; a disclosure that only appeared alongside pending changes
  would be missing exactly when it is needed.
- **Not printed when there is nothing to be blind to.** With no lock, no
  observation exists — an unconditional banner is noise, and noise is how a
  warning stops being read.
- **The count is what plan is BLIND TO, never what drifted.** Establishing drift
  requires reaching the machine. A count presented as "N drifted" would be this
  same defect one level up.

### Contract

`plan-declares-its-quantifier-v1` — three equations, three bindings. **40/40 →
43/43 bound.** Its precedent is `apply-converges-observed-drift-v1`, written
after #305 showed every stated equation holding while the machine was never
looked at. That closed the quantifier for `apply`; this closes it for `plan`, by
disclosure rather than by widening the domain.

`plan_ranges_over_config_and_lock_only` is stated explicitly so that making plan
host-aware must contradict a written equation rather than quietly grow.

Both stated failure modes were injected and both go red: removing the disclosure
fails two of three tests; making it unconditional fails the no-lock test.

### Note for operators

If you have been reading `plan` as "is this machine converged", it was answering
a narrower question. `forjar drift --tripwire` is the host-truthful gate and
exits non-zero on real drift — it has existed for some time and is easy to miss.


## [1.19.0] — 2026-08-26

**`state: absent` did nothing for any file forjar did not create**, and the lock
stopped being able to confuse a spec for an observation.

### `state: absent` never removed anything forjar had not made (#339)

`determine_absent_action` returned `NoOp` when a resource had no lock entry. The
reasoning was written down in `why.rs`:

> `state: absent — resource not in lock, nothing to destroy`

That is a claim about the **lock**, not about the machine, and it is backwards
for the ordinary case. The reason to declare a file absent is normally that it
*exists* and forjar did **not** create it — a legacy file, a leftover, a stale
drop-in. Those are exactly the resources with no lock entry. So `absent` worked
only for files forjar had made itself, which is the case where you would simply
delete the declaration instead.

Every surface reported success. Reproduced in a clean sandbox with **no lock
file at all**, so this was never lock staleness:

| command | reported | file |
|---|---|---|
| `plan` | `no changes` — `0 to destroy, 1 unchanged` | present |
| `apply --yes` | `0 converged, 1 unchanged` — *Apply complete* | **survives** |
| `drift` | `Checking sandbox (0 resources)... No drift detected` | present |
| `apply --yes --force` | `1 converged` | removed |

`drift` did not merely miss them — it reported **zero resources**, so
absent-state resources were outside its accounting entirely.

It surfaced removing `/etc/sudoers.d/noahgift` from a fleet controller: a
dormant `NOPASSWD: ALL` grant for a user that does not exist, mode 0644 so sudo
skipped it, blocking every sudoers change on the host. A plain apply printed
`Apply complete` and left it there. **Declaring a file absent for a security
reason got you a green report and a live file.**

**Why the fix does not resurrect GH-229.** That bug was the mirror image:
`Destroy` was returned for anything in the lock, and since a successful destroy
writes the resource back as `converged`, the plan re-emitted `Destroy` forever.
Its fix added the hash check separating *converged as present, now redeclared
absent* from *the destroy already ran* — and that check is what makes `Destroy`
safe here. `rm -rf` is idempotent, the first apply records the absent-form hash,
the second takes the already-converged branch. Fixed point after one apply,
reached by observing the target rather than inferring from the declaration's
history.

**A divergence that predated the bug.** `explain_absent` decided for itself, and
differently: it returned `Destroy` for *any* locked resource — the pre-GH-229
rule, without the hash check — so `forjar why` said "will be removed" for a
resource `forjar plan` correctly no-ops. An explanation that derives its own
answer is not an explanation of the decision; it is a second decision that
happens to be printed. It now delegates.

Eight tests asserted the old behaviour as the requirement. One carried the
comment `// no lock — resource never existed`, which is precisely the assumption
that made this a defect.

### The lock now separates SPEC from STATUS (#337, step 1)

#305 — the defect 1.18.0 was released to fix — was a spec/status conflation bug.
Two different digests lived in the same untyped `details` map under string keys,
and every decision path read the wrong one:

| key | computed | read by |
|---|---|---|
| `live_hash` | on the **target**, through the transport | nothing, for five months |
| `content_hash` | on the **controller**, only when `content.is_some()` | drift detection |

The doc comment was the bug, written down: `hash` holds
`hash_desired_state(resource)` — the config, which never touches a machine — and
was documented as *"BLAKE3 hash of the resource's observable state"*.

`ResourceLock` now carries a typed `observed: Option<String>`, read through
`observed_state()` and written through `set_observed_state()`. A typed field
cannot be reached for by the wrong string key. `None` means **not observed** — a
third state, distinct from "observed and unchanged" — so drift skips rather than
inferring agreement.

Adding the field made all 159 construction sites declare which one they meant,
and two were wrong in a way review would not have caught: `record_success` was
passing `None` where the live digest belongs, and `--refresh` wrote only the
`details` copy, which would have left every reader on a stale digest. Two stores
with readers split between them is #305 rebuilt inside its own fix.

**Backward compatible.** `observed_state()` falls back to `details["live_hash"]`
on the read path only, so every existing lock keeps working and the fallback
cannot reintroduce two writers.

### Also

- `detail_str` replaces four hand-written `Some(Value::String(s))` matches.
- `.pmat/baseline.json` refreshed; a stale baseline from #333 had been failing
  the TDG gate on *every* commit in the repo, citing a file the committer had
  not touched.


## [1.18.0] — 2026-08-24

**`apply` converges what drifted on the target.** 1.17.0 and every version before
it reported `unchanged` for a file changed behind forjar's back, and `drift` did
not report it either — so a drifted file was neither detected nor corrected by
normal operation. On the paiml fleet, **320 of 329 locked file resources were
invisible to drift detection.**

This release is unusual in that most of it is fixing the first attempt. The
convergence fix (#307) shipped five defects of its own, an adversarial release
gate returned **3/3 NO-GO**, and 1.18.0 is what came out the other side. The
NO-GO reasoning is worth keeping: 1.18.0-as-first-written was *strictly weaker*
than 1.17.0, because one `--dry-run` silenced drift for every resource type on a
machine — converting a file-only blindness into whole-machine, operator-triggerable
silence.

### The root cause (#305, #297)

forjar recorded **two** observables per file resource on every apply:

| | covers | computed |
|---|---|---|
| `live_hash` | content + owner + group + mode + existence | **on the target**, through the transport |
| `content_hash` | bytes only, and only when `content.is_some()` | **on the controller** |

`detect_nonfile_drift` excluded `ResourceType::File`, so the complete oracle was
written every run and **read by nothing**. The exclusion arrived with the comment
"already handled by detect_drift_impl", which was false when written — `source:`
support had landed 3h49m earlier without extending `build_resource_details`. A
later refactor deleted the comment, so the false premise stopped being visible.

`ResourceStatus::Drifted` was a defined enum variant that **nothing ever wrote**.

### Fixed

- **`apply` converges observed drift** rather than refusing it. `--force` was
  never a repair: it empties the lock map so every resource re-applies.
- **A managed directory does not drift because files were added inside it.**
  `stat` size tracks entry count (4096 → 12288 at 400 entries); folding that into
  the live hash would have marked every managed directory permanently drifted and
  permanently un-appliable.
- **`Drifted` means "needs work", not "stop looking"** (#310). The detectors
  re-check it. Without this the CI tripwire fired once and then reported clean
  forever over a still-tampered file.
- **`apply --dry-run` no longer writes the lock**, and a **refused** apply no
  longer writes before being refused.
- **Templates are resolved before comparison** — a regression of PMAT-197, which
  `cli/drift.rs` had carried the fix and the reason for all along. 112 templated
  paths and 23 templated task commands were re-applied on every run.
- **Drift asks the machine, not the controller.** `check_file_resource_drift`
  routed through the transport only for *container* transports; every other
  machine — including plain SSH — hashed the controller's filesystem and reported
  it as the remote host's state. Measured: a file present locally and absent on
  the target produced "No drift detected".
- **A docker resource's identity is declared intent**, not `docker inspect`'s
  full output, which carries `StartedAt` and changes on its own every few
  seconds. Every apply was tearing down and recreating every container.
- **A symlink at a managed path is replaced, not written through.** `>` and
  `chmod` follow links, so forjar wrote declared content and mode onto arbitrary
  paths with its own privileges; the dangling-link variant was a create primitive.
- **`group:` without `owner:`** emitted no ownership command at all, then reported
  converged.
- **The cargo package observable checks the binaries**, not just `.crates.toml`.
  Metadata survives a pruned `$CARGO_HOME/bin`, which is why six fleet-wide
  toolchain deletions produced zero drift findings.
- **Every transport call on the apply path is bounded.** One host that connects
  and then stalls used to hang the whole run with zero output.

### Contracts

`apply-converges-observed-drift-v1` is new. Its `apply_reads_what_drift_reads`
equation initially **encoded the raw-resources defect as its specification** —
directly above two invariants saying the opposite. A guard that specifies the bug
cannot fail on it. Corrected, plus `observation_is_bounded`.

`idempotent-apply-v1` gains a `scope_boundary` saying out loud what its equations
do **not** range over: they observe no machine, so a deleted file still plans NoOp
and correctly so. The defect violated no contract, which is the part worth fixing
in the corpus.

### Known limits of the verification

The release gate ran 166 agents across 8 competitive-research lanes and 10
adversarial falsification lanes — and **every lane used `addr: 127.0.0.1`**, where
controller and target are the same box. It structurally could not test the
distinction this release exists for. The transport defect above was found
afterwards, by hand, with two real hosts.

## [1.17.0] — 2026-08-23

Everything in the unpublished 1.16.0 internal build — six release blockers,
including arbitrary command execution on target machines via a `file` resource
whose content contained the heredoc delimiter — plus all 14 ledger regressions.

### The regressions

Defects already recorded in `docs/cli-defects.json` under `confirmed`, verified
against 1.12.3, still reproducing at 1.16.0. They survived 1.13, 1.14, 1.15 and
1.16 — not because they were hard, but because nothing ever re-ran the ledger's
own repros.

**Fixed**

- **`state-decrypt` accepted any passphrase.** It counted errors and returned
  `Ok(())` regardless, so a wrong passphrase exited 0. In the shipped build —
  which has no `encryption` feature — it reported skips and success for state it
  could never have read. It now refuses up front and names the missing feature.
- **`status --hash-verify` counted hashes instead of comparing them**
  ("1/1 resources *have* BLAKE3 hashes"). It now recomputes, reports
  match/MISMATCHED/unverifiable separately, and exits non-zero on a mismatch.
- **`drift --tripwire -m <unknown-machine>`** reported no drift over ZERO
  machines. A typo in a cron'd `drift --tripwire -m intel` silently stopped
  checking anything and reported healthy forever.
- **`lock-prune --yes`** announced a prune and left the lock byte-identical.
- **`stack-diff` was blind to twelve config fields**, including `name` and
  `policy`. The comparison enumerated a hand-written field list; it now
  destructures `ForjarConfig` exhaustively, so a new field is a compile error in
  the differ.
- **`validate --json` emitted zero bytes on failure** — the one case a machine
  consumer needs the structured errors.
- **`audit --json` Debug-printed the event into a string**, making `run_id`,
  `operator` and `config_hash` unreadable without re-parsing Rust syntax.
- **`run` executed unexpanded `{{params.*}}`** and ignored `--param`;
  **`run --json` never executed** and masked a failing task's exit code;
  **`trigger` reported actions fired and ran nothing.**
- **`agent --auto-apply` never remediated.** Two bugs: the effect was a boolean
  computed from the flag, and the agent carried a parallel drift detector that
  read a lock path forjar has never written.
- **`retry-failed` never saw a recorded failure.** It string-matched
  `"ApplyCompleted"` against a log serialised `"apply_completed"`.

**Rejected, deliberately**

- `force-and-rollback-report-zero-actual-changes` describes **intended,
  contract-specified behaviour**. `apply-summary-distinguishability-v1` defines
  `forced_noop_count` as lock-based, its invariant holds, and a previous fix at
  that site was reverted as a regression. Moved to `rejected`. Its genuinely
  misleading *wording* is fixed: the note now says "N differed from the lock"
  and names `forjar drift` for the live question.

### Added

- **`ledger-replay`**, a required proofs job that re-runs the ledger's own repros
  and fails when one still reproduces. It prints its denominator every run, fails
  when it replays zero entries, and treats a timeout or broken sandbox as an
  error rather than a skip.
- A **`contracts`** CI job that validates every contract and resolves every
  falsifier citation. `pv audit` counts declarations without resolving them, and
  no CI job ran `pv validate` at all — which is how an invalid contract shipped
  on the 1.16.0 branch.


## [1.16.0] - 2026-08-21 — INTERNAL BUILD, NOT PUBLISHED

**This version was deliberately never published to crates.io and never tagged.**
It was built and deployed to our own infrastructure only.

Six release blockers were found by the mandatory pre-release dogfood and fixed —
including arbitrary command execution on target machines driven by managed file
content. A follow-up audit then confirmed **14 regressions**: defects already in
`docs/cli-defects.json` under `confirmed`, verified against 1.12.3, still
reproducing. They had survived 1.13, 1.14, 1.15 and 1.16, because nothing ever
re-ran the ledger's own repros.

The judgement call was whether to publish anyway, since those 14 are equally
present in the published 1.15.0 and so are not a regression against what users
have. The decision was **no**: "not worse than last time" is not a release
standard, and putting known-defective behaviour in front of users is not excused
by the previous release having had it too. So 1.16.0 took the security fixes
internally, and 1.17.0 carries them to crates.io with the 14 cleared.

See the `1.17.0` entry for the full list of what shipped in both.


### Fixed

- **`--yes` no longer disables the BLAKE3 state-integrity gate** (FJ-1270).
  The pre-apply check was written `has_errors(&issues) && !yes`, and `--yes` is
  documented as "skip confirmation prompt (CI mode)" and is *mandatory* for any
  non-interactive apply. So every scheduled apply, every CI apply and every
  `ExecStart=… forjar apply --yes` unit ran with tamper detection off: over a
  lock file that did not match its `.b3` sidecar, apply printed
  `ERROR: integrity check failed`, converged anyway, and exited 0.

  Prompting and integrity are now separate concerns. `--yes` means "do not
  prompt" and nothing else; an integrity failure exits non-zero with or without
  it, and no host is touched. No apply flag lifts the gate — the check takes no
  override argument at all, so there is nothing to reach for.

  The refusal names the recovery instead: restore the state
  (`forjar snapshot restore` / `forjar generation`), or bless a known-good lock
  with `forjar reseal --all`, which was already the documented command for a
  lock and sidecar that have legitimately diverged. That path is now covered by
  a test, so the advice cannot rot into a gate with no way out. A replacement
  `--ignore-state-integrity` flag was considered and rejected: it asserts
  nothing about the state it waves through, and it is the kind of flag a CI job
  acquires permanently after one bad night — which is how this gate was lost the
  first time. It would also buy nothing for a corrupt-YAML lock, which fails to
  parse at load whether or not the check ran.

- **The published `install.sh` exited 127 on `--help`, and `dist --verify` said
  PASS.** The generator emitted the argument parser *above* the block defining
  `info`/`warn`/`die`/`usage`, so the very first thing a user ran hit
  `usage: not found`, and every error path before the definitions printed
  `die: not found` instead of its message. Generator output, the committed
  file, and the copy served from raw.githubusercontent.com were byte-identical,
  so this was live.

  `sh -n` cannot catch this by construction: a forward call is valid POSIX
  syntax that fails only at runtime. Every existing guard was a text or byte
  assertion, so nothing ever executed the script. `dist --verify` now **runs**
  it — `sh install.sh --help` must exit 0 and print usage, and an unknown flag
  must reach `die()` with exit 1 — inside a PATH sandbox whose first entry
  shims curl/wget/sudo/tar/install/cp/chmod/mktemp to refuse, so verifying can
  never install anything.


### Added

- **`nas_archive` resource type** ([#282](https://github.com/paiml/forjar/issues/282)).
  Disk *reclaim* has been a first-class resource since FJ-036; disk *archival* —
  its mirror, and the operation that **deletes originals** — was a shell script
  with its policy in a string literal. Five directories on lambda-labs were never
  archived because their names were not typed into that string, invisible to
  `plan` and `drift` because "a file exists with this sha" was perfectly
  converged over a wrong list.

  The type forbids the dangerous shapes: a destination inside or equal to the
  source (the move-onto-itself shape), an empty dir list, and a path where a
  directory name belongs. Containment is component-wise, so `/mnt/unas-old`
  beside `/mnt/unas` is still accepted.

  Six defects found reviewing the predecessor script are encoded once instead of
  per-copy: the verify fails **closed**, caches are dropped before comparing,
  inventories are compared as well as rsync output, `lsof` cannot abort the run,
  the source inventory is captured before the copy, and CIFS-hostile trees are
  refused.

  Admission is measured in **bytes held in small files**, not file count and not
  the small-file share of the count. Both proxies were tried and both misfire:
  `/home/noah/data/courses` is 755 G in 7,426 files, 46% under 64 KiB — but
  23.4 MB in small files against 754.9 GB in large ones, so the small files cost
  ~3 seconds inside a ~36-minute move. A file-count ceiling refused it outright;
  a 50% share threshold passed it for the wrong reason.

  `apply` installs the script and arms the timer; it does not move data. Running
  the script by hand is a dry run unless `ARCHIVE_EXECUTE=1`.

  Contract: `contracts/nas-archive-v1.yaml` — 6 equations, 14 proof obligations,
  14 falsification tests, 3 Kani harnesses, quorum-validated against git-annex,
  Nix gc roots and Terraform plan/apply.

### Fixed

- **forjar's own `if` collided with the condition it was given**
  ([#281](https://github.com/paiml/forjar/issues/281)). A `completion_check`
  written as a YAML folded scalar (`>-`) arrives collapsed onto one line, and
  `verdict::assert_that` inlined it into `if {condition}; then`, putting
  forjar's `if`/`then` on the same line as the condition's `do`/`done`. bashrs
  SC2136 and SC2135 read that as a malformed `if`; both are `SC2*`, which
  `validate_script` does not filter, and both are Error severity — so
  `forjar apply` aborted the resource and JIDOKA cascaded to its eight
  dependents, on a check whose source contains no `if` at all. The condition now
  gets a line of its own, verified running under both `dash` and `bash`.

- **An I8 rejection never showed what it rejected** (also #281). The sanitised
  script was built, linted and dropped, so the error named a rule and a line
  number for text nobody could see — and the script is *generated*, then
  rewritten again by `strip_data_payloads`. The rejection now prints that exact
  text, line-numbered.

### Changed

- bashrs 6.66.3 → **6.68.0**. 6.66.3 raised two SEC010 false positives on
  forjar's own generated scripts, so the I8 gate rejected output forjar
  produced. 6.68.0 also fixes SC1028/SC2104/SC1078 quote-blindness
  ([paiml/bashrs#243](https://github.com/paiml/bashrs/issues/243), #244, #245).
  Related: [#285](https://github.com/paiml/forjar/issues/285) — with 6.68.0
  linked, `purifier.rs`'s blanket `SC1*` exclusion can likely be retired.

## [1.15.0] - 2026-08-19

Same failure shape as 1.14.0 — **reporting a result that was never measured** —
found this time from the consuming side, during a live fleet outage.

Note: 1.14.0 was prepared but never published to crates.io, so this release
also carries everything listed under 1.14.0 below.

### Fixed

- **A check that could not run reported the config as clean.**
  `check_unknown_fields` re-parses raw YAML as a second pass and swallowed a
  parse failure as `Vec::new()` — indistinguishable from a clean config.
  paiml/infra's `machines/lambda-labs/forjar.yaml` reported `OK: 82 resources`
  while carrying `fs_type:` (the field is `fstype`), and the identical typo in
  a sibling config was correctly rejected. Same binary, opposite answers. The
  cause was a duplicate resource key 1200 lines away, which disabled
  unknown-field checking for the entire file.

- **Unresolved secret placeholders were emitted as credentials.**
  `resolve_or_fallback` returns the unresolved resource by design; nothing
  bounded the consequence. A `file` with `content: "API_KEY={{secrets.NAME}}"`
  wrote that literal string to disk. Guarded at codegen dispatch, so one
  unresolvable secret fails one resource rather than the whole machine.

- **A multi-line `completion_check` emitted invalid bash.** A YAML `|` block
  scalar keeps its trailing newline, so the appended `; }; then` landed on its
  own line — an empty statement, `syntax error near unexpected token ';'`.
  Fourteen resources on one host failed identically on a single apply.

- **The cargo check trusted cargo's install record, not the binary.**
  `cargo install --list` is a *record*; it is a different file from the
  binaries and nothing keeps them in agreement. After a CI cache-prune emptied
  a shared `~/.cargo/bin`, `apply -t stack-tools` reported 5 of 5 resources
  converged on a host with no rustup, no cargo and no rustc. The record is now
  used only for *which binaries a crate owns*; each one is then run.
  Includes a cargo-subcommand fallback (`cargo-X X --version`), without which
  `cargo-mutants` and `cargo-llvm-cov` are reported missing forever, and the
  version is matched against what the **binary** reports — a path-installed
  crate records its source dir in the header, and a record can be stale while
  the binary is correct.

- **`--refresh` was a dead flag.** Documented as "Re-run check scripts, only
  re-apply what fails" and read by nothing in production code. It returned in
  0.1s without contacting the host and reported `1 unchanged` over a binary
  that had been reduced to a dangling symlink. This is why a broken host could
  report converged: `apply` compares config to its lock and never looks at the
  machine. It now runs each in-scope resource's check on its host and evicts
  failing lock entries. Plain `apply` deliberately stays lock-based.

- **Repair could not overwrite a dangling symlink.** `cp` refuses
  ("not writing through dangling symlink"), and so does `cp -f` — which is the
  exact state a cache-prune leaves behind, so the one thing most needing
  repair was the one thing that could not be repaired. Placement now uses
  `install`, which is also portable to macOS unlike `cp --remove-destination`.

### Security

- **h2 0.4.13 → 0.4.16** for RUSTSEC-2026-0258 (unbounded empty DATA frames;
  unbounded memory growth or a panic on overflow). Transitive via
  hyper/reqwest; lockfile-only.

## [1.14.0] - 2026-08-17

A release about one failure shape: **a check that reported confidently on
something it had not measured.** Sixteen issues, all of that family.

### Fixed

- **`composite_hash` was not injective** (#235). NUL-separated components with
  no length framing collide: `["a\0b"]` and `["a", "b"]` hashed identically.
  This is the store's address function, so two different derivations could
  claim one store path. Now domain-separated and length-prefixed.

- **`prove` reported hash-determinism PASS for non-deterministic builds**
  (#248). It compared one pure function against itself — a tautology that
  could not fail. It now checks the codegen phases that can actually differ.

- **`execute_sync` reported the planned replay count as the executed count**
  (#249). A partial replay reported as complete.

- **Purity was reported but never enforced** (#241), and its monotonicity
  invariant was dead in production because `dep_levels` was always empty.

- **The store root was a hardcoded root-owned const** (#239) — unprivileged
  users could not use the store at all. Now resolved with a writability probe
  and a `FORJAR_STORE` override.

- **A task reported converged without reaching its declared state** (#254).
  `completion_check` gated whether the command *ran* and was never
  re-evaluated after, so "converged" meant "the command exited 0". On
  paiml/infra's `lean-toolchain`, `sudo: true` made `$HOME=/root`; every
  command succeeded, forjar reported `1 converged, 0 failed`, and
  `command -v lean` failed immediately afterwards.

- **The cargo package check asked the PATH, not cargo** (#257). `command -v`
  finds a binary whose name matches; it cannot tell you the crate is
  installed. Now `cargo install --list`.

- **`apply -r` prompted with a count it would not act on** (#253). The
  confirmation counted the *unscoped* plan: `plan -r X` promised 1 while apply
  offered 69. Execution was correctly scoped throughout — apply acted on 1 —
  but the prompt is the number an operator approves on, and
  `plan-apply-equivalence-v1` obliges the two to agree.

- **Two container tests asserted a wall-clock budget** (#259) — 4s in
  isolation, over 30s under the full suite, same commit. They measured how
  busy the machine was. They now assert dispatch provenance.

- **Five contracts had never validated** (#251), for two layers of reasons:
  proof-obligation types outside the schema vocabulary, then a flat
  `enforcement` block where the schema wants named rule structs, a unit
  smuggled into a u32 `bound`, and an unknown kani `strategy`.

### Added

- **A named library surface** (#240, #245) — `forjar::api` re-exports the 7
  functions and 4 types a consumer needs for content-hash staleness, instead
  of 1844 public items across 195 modules with no supported subset.

- **A CI job that runs the proofs, and proofs that can actually run** (#242).
  Kani harnesses and Lean proofs sat in the tree, cited by name as evidence in
  `contracts/*.yaml`, and nothing executed them — they did not even compile.
  Fixing the compilation only revealed the real state: of 21 harnesses, 7
  failed, 2 were never reached, and 2 were intractable (117 min, and 48 GB of
  RSS at 48 min).

  Two root causes, both now rules rather than one-off fixes:

  1. **Symbolic input reaching allocating code.** `format!` on a validator's
     error path drags `core::fmt` into the model, and CBMC models every path —
     not merely the one the property asserts on. Validators a harness drives
     now return a verdict (`classify_remote`, `hysteresis_holds`) and render
     the message in the caller. 117 min → 104 s; 48 min → 35 s.
  2. **A model checker cannot verify through a cryptographic hash.** Measured:
     blake3's default build fails outright (`foreign "C" function syscall`),
     and its portable `pure` build reached 29.1 GB of RSS still running at 36
     minutes. Nine harnesses reached a hash. Three were tautologies about the
     `blake3` crate; the rest are discharged executably, two of them by tests
     written to replace them because they had no coverage at all.

  A contract citing a proof that does not exist is the same defect one level
  up, so `every_harness_a_contract_names_actually_exists` now guards it — and
  found two pre-existing cases on its first run, where Lean theorems were
  declared under `kani_harnesses:`.

  Result: **20 harnesses, 20 verified, 0 failed.**

- `LICENSE-APACHE`, which `Cargo.toml` had claimed for some time (#243).

### Changed

- The README no longer claims "Pure Rust with zero C dependencies" (#238);
  there are 8 C-backed crates in the default tree.

- `dist-output/` is removed and gitignored (#256). Release generates into
  `/tmp/dist-output`; the copy committed at the repo root had drifted from the
  maintained `install.sh` and carried all 7 of the repo's bashrs SEC findings.

### Known limitations

Six issues remain open and are **features, not defects** — deliberately not
rushed into this release:

| # | |
|---|---|
| #236 | store has no output-content digest (no dedup, no corruption detection) |
| #244 | undeclared task inputs are undetectable |
| #246 | byte-identity is the only equivalence predicate |
| #247 | no regenerate-and-compare verification mode |
| #237 | no default feature set — `default-features = false` is a no-op |
| #228 | registry push still shells out to curl |


## [1.13.2] - 2026-08-16

### Added

- **`forjar dogfood` — exercise generated artifacts against reality** (FJ-038).

  Three releases in two days each fixed the previous one, and every one had
  passed 12,904 unit tests, a five-gate clean room and a 19-check CI run. The
  common cause was not missing tests: it was that the fixtures and the code
  shared an author, so each fixture confirmed the assumption it was meant to
  test. The rclone stub emitted whichever status characters the author believed
  in. The cargo fixture carried both marker files because the author believed
  both were present.

  **A test you author cannot falsify a premise you hold.** `forjar dogfood`
  invokes the real external tool and builds the on-disk shapes that really
  occur, then asserts reality agrees with what the code assumes:

  - `backup_sync` runs `rclone check --combined` against a four-case fixture and
    confirms `= * + -` mean what the coverage counters assume;
  - `disk_budget` builds all four real cargo layouts — repo target root, per-arch
    subdirectory, cargo registry, and a `cc`-style source dir named `target` —
    and confirms the first two are detected and the last two are not;
  - `file` and `cron` execute their emitted shell under **bash**, the interpreter
    every forjar transport actually uses.

  A missing external tool is a FAILURE, not a skip: dogfooding a resource built
  on a tool's output format, without that tool, proves nothing.

  Coverage is declared by an **exhaustive match** over `ResourceType` with no
  wildcard arm, so a new resource type fails to compile until its dogfood status
  is stated, and `NotApplicable` requires a written reason that is printed on
  every run. The previous `scripts/dogfood-use.sh` covered only `file` resources
  and still reported success while two new resource types shipped broken; a gate
  that can silently stop covering things is worse than none, because it reports
  GO with authority.

  Verified by mutation — reintroducing each shipped bug turns the gate RED:

  ```
  both-markers cargo rule (1.13.1) -> FAIL disk_budget: repo target root NOT detected
  inverted rclone +/-     (1.13.0) -> FAIL backup_sync: counter keyed on wrong character
  ```

- **`forjar codegen -r <resource> --phase apply|check|state-query`** — emit the
  shell a resource generates, resolved as `apply` would resolve it. A resource
  whose real payload is synthesised shell cannot be dogfooded, or debugged, if
  the artifact cannot be got at.

### Fixed

- **`disk_budget` matched no cargo target directory on a real fleet machine.**
  Detection required BOTH `CACHEDIR.TAG` and `.rustc_info.json`. Measured on
  lambda-labs across a 4.6 TB `targets/` tree: **zero of 16** marker-bearing
  directories carried the pair.

  ```
  targets/<repo>                 .rustc_info.json,  NO CACHEDIR.TAG
  targets/<repo>/<arch-triple>   CACHEDIR.TAG,      NO .rustc_info.json
  ```

  cargo writes `.rustc_info.json` at the target root and `CACHEDIR.TAG` in the
  per-arch subdirectories, so the conjunction is satisfied by neither. The
  reaper triggered at 94% used, enumerated nothing, reclaimed 0 bytes and
  reported `health=inert` — the exact silent-inertness the resource exists to
  prevent, reached by a different route.

  A directory is now a cargo target dir when it has `.rustc_info.json`
  (definitive), **or** `CACHEDIR.TAG` together with a `debug/` or `release/`
  subdirectory. That second clause is what still keeps the reaper out of
  `~/.cargo/registry`, which carries `CACHEDIR.TAG`, lacks `.rustc_info.json`,
  and whose children are `src/`, `cache/`, `index/` rather than build output.

  Both directions are pinned by falsification tests built from the measured
  layouts, and both were verified to turn RED under mutation: restoring the
  conjunction fails the per-arch test, and dropping the build-output
  requirement fails the registry-protection test.


## [1.13.1] - 2026-08-15

### Fixed

- **`backup_sync` read rclone's `--combined` status characters backwards, and
  the error inflated coverage.** They are not the intuitive way round:

  ```
  + path   missing on the DESTINATION  -> present locally, NOT backed up
  - path   missing on the SOURCE       -> only in the remote (stale)
  ```

  1.13.0 counted `-` as "missing from the remote". Files that were genuinely
  not backed up produce `+`, which nothing counted — so they fell out of the
  coverage denominator entirely and a backup **missing data reported higher
  coverage than one that had all of it**. That is the precise class of
  overstated-health failure the resource exists to prevent, shipped inside it.

  `+` now feeds the missing count. `-` is tracked separately as
  `stale_in_remote` and deliberately excluded from the denominator: a file
  present only in the remote means the local copy was deleted, not that
  anything is unprotected, and counting it would make every local deletion read
  as a backup fault until the next sync.

  Caught by running `rclone check --combined` against a real fixture rather
  than trusting the flag's name. The regression test now asserts the mapping
  explicitly, and the falsification stub emits rclone's real characters.

- **`a_missing_rclone_binary_stops_the_run` was host-dependent.** It relied on
  rclone not being installed on the machine running the tests, and broke the
  moment rclone was deployed. It now builds a hermetic PATH containing only the
  utilities the preflight needs.


## [1.13.0] - 2026-08-15

Two new resource types, both born from the same failure mode on one machine:
a guard that was deployed, enabled, reporting success, and doing nothing.

### Added

- **`disk_budget` — free space as declared machine state** (FJ-036).

  lambda-labs reached 100% on `/` (1.2 G free) while a reaper ran nightly on
  schedule and exited 0 every time. Over the preceding month it reclaimed 1.6 G
  total, across a slide from 370 G free to 1.2 G and through an earlier
  100%-full event. It was deployed, enabled, and `systemctl` reported it active
  throughout. Three independent defects, each individually sufficient:

  - a fixed 7-day idle TTL on a box whose build trees turn over in two days, so
    every candidate was legitimately "recent" and it correctly declined to
    delete anything, all the way to full;
  - build directories matched by **name** (`target|target-local|target-private`),
    so the 189 G living in `.target` was never even enumerated;
  - it never read `df`, so a run that reclaimed nothing at 100% pressure was
    indistinguishable from a healthy no-op.

  A `disk_budget` declares watermarks per filesystem. A high watermark triggers
  a reclaim pass; the pass runs until a low watermark is restored, oldest-first,
  and halts there rather than exhausting its candidates. The two thresholds
  cannot be collapsed into one — hysteresis is enforced at parse time, because a
  pass that stops while still above its trigger re-fires on every tick.

  Candidates are found **behaviourally, never by name**: cargo build directories
  by the markers cargo itself writes (`CACHEDIR.TAG` *and* `.rustc_info.json`),
  git worktrees by asking git. Requiring both cargo markers is what keeps the
  reaper out of `~/.cargo/registry`, which carries the tag and not the info file.

  Crucially, **a triggered pass that misses its target exits non-zero**, so an
  inert reaper becomes a failed unit and is visible to `forjar drift` instead of
  silently green. `state_query` publishes health *classes* on stdout and raw
  byte counts on stderr, so volatile values never enter the drift hash.

- **`backup_sync` — an offsite copy that must prove it exists** (FJ-037).

  The same machine held ~2.1 TB of irreplaceable media on a 4-wide RAID0 with no
  parity, and zero bytes of it anywhere off that array, while an hourly job
  reported `Backup complete` for months. It rsynced a directory to a symlink
  pointing back at that same directory, and its success metric ran `find` on
  that symlink without `-L` — printing `Files: 0` while 77 matching files sat
  there. Structurally zero on every input, not merely on an empty one.

  `backup_sync` rejects a destination that is not an rclone `remote:path`, and
  proves at runtime that the remote is *configured and reachable* before a byte
  moves — an unconfigured rclone remote silently degrades to a local path, which
  is the same self-referential failure by another route.

  Health is a count of files verified present in the remote **by checksum**
  (`rclone check --combined`), compared against the source. Zero examined or zero
  matched is a failure, not a pass. A run below the declared coverage threshold
  exits non-zero.

  `apply` deliberately does *not* run the sync, unlike `disk_budget`: seeding
  terabytes takes days under provider upload caps, and a deployer that runs the
  job also writes the status file that is supposed to be evidence the *service*
  ran. `apply` arms the timer; `state_query` reads the journal, which the
  deployer cannot forge.

  forjar owns the generated `rclone.conf` so the remote definition is declared
  state rather than a manual step that can go missing. Backend and options live
  in the repo; the OAuth token arrives through the secrets provider. A literal
  token is refused at parse time, an unresolved `{{secrets.x}}` at codegen, and
  the file is written under `umask 077` at 0600 with an atomic rename.

### Fixed

- **Removing a systemd resource no longer leaves an orphaned unit.** `state:
  absent` deleted unit files while the unit was still loaded, leaving it
  `Active: failed` with *"Unit to trigger vanished"* — invisible to an apply
  that reported converged. Teardown now stops, disables, removes, reloads, and
  clears the failed state, in that order.

- **`hash_desired_state` now covers scripts a handler generates.** A resource
  whose payload is synthesised is not fully described by its declaration: two
  forjar versions can emit different scripts from identical YAML. The planner
  compared only the declaration, reported `unchanged`, and left machines running
  the previous generated artifact. All three emitted scripts are hashed — folding
  in only `apply` would pin `apply`=unchanged against `drift`=drifted forever,
  with nothing re-recording state.

- **`RESOURCE_FIELDS` completeness is now enforced by reflection.** A field added
  to `Resource` but missing from the parser's hand-maintained allow-list was
  accepted by serde and then rejected by validation as `unknown field`, so a
  fully-implemented, fully-tested feature was undeclarable in YAML. A test walks
  the serialised struct, so the next omission fails a test instead of shipping.

- Templated values in reclaim roots and backup sources are resolved. An
  unexpanded `{{params.home}}` silently matches nothing, which for a reaper or a
  backup means "protects nothing" while reporting success.

### Notes for handler authors

Both handlers ship a test that runs every emitted script through
`purifier::validate_script` — the same call `forjar apply` makes. Its absence let
six I8 violations ship in `disk_budget`: the resource passed 12,000+ tests and
was rejected on every machine, because nothing in the suite exercised the
purification path production uses. If you add a resource type, add that test.

## [1.12.6] - 2026-08-12

### Fixed

- **`build --push` now names the missing binary instead of reporting an errno**
  ([#224](https://github.com/paiml/forjar/issues/224)). Every OCI registry
  request shells out to `curl`, an undeclared runtime dependency. On a host
  without it the first HEAD died as `curl HEAD: No such file or directory (os
  error 2)` — which names neither curl nor the fact that a required external
  binary is absent, and reads like a network or registry fault.

  A preflight at `push_image()` — the single funnel every push goes through —
  now fails early with an actionable message, before any partial upload begins.

  Found by infra's clean-room gate (a container holding only what the crate
  declares) while GitHub CI was green on the same commit, because the CI image
  happens to ship curl. A user running `cargo install forjar` on a minimal host
  would have hit the original error.

  This makes the dependency legible; it does not remove it. Removing it is
  #228, done in Unreleased. (The suggestion recorded here — "the crate already
  compiles `reqwest`" — was wrong: `reqwest` is async-first and
  `reqwest::blocking` panics when called from inside an async context, which is
  exactly what the MCP path is.)

## [1.12.5] - 2026-08-12

### Changed

- **bashrs floor raised `6.64.0` → `6.66.3`** (lockfile moves 6.66.0 → 6.66.3).
  forjar surfaces bashrs' linter directly to users — `bashrs::linter::lint_shell`
  in the purifier, plus `forjar lint` and the MCP handlers — so bashrs' lint
  fixes are forjar's user-visible behaviour.

  This is a **floor** bump, not just a lockfile refresh, and deliberately so:
  bashrs 6.66.3 retires MAKE016, whose autofix **corrupted Makefiles**. A caret
  range still admitting 6.64.0 would let a consumer resolve back into a
  Makefile-corrupting autofix, which matters because v1.12's headline feature is
  Makefile ingest.

  What forjar users gain: no more spurious diagnostics inside quoted heredocs
  (`<<'EOF'` bodies are literal text, not shell — provisioning scripts and
  `command:` blocks are full of them), MAKE003 no longer trips over Make's `$$`
  escape, and MAKE010 recognises `|| exit` / `|| return` / `|| die` tails as
  error handling.

  No API changes were required: the full suite passes unmodified against 6.66.3
  (12776 passed, 0 failed).

## [1.12.4] - 2026-08-11

### Fixed

- **Dogfooding sweep of the published 1.12.3 across CLI / MCP / LSP / HTTP**
  ([#208](https://github.com/paiml/forjar/issues/208)): 101 confirmed defects,
  4 of them BLOCKERs. Resolved in
  [#216](https://github.com/paiml/forjar/pull/216) together with
  [#211](https://github.com/paiml/forjar/issues/211),
  [#212](https://github.com/paiml/forjar/issues/212),
  [#213](https://github.com/paiml/forjar/issues/213),
  [#214](https://github.com/paiml/forjar/issues/214) and
  [#215](https://github.com/paiml/forjar/issues/215):

  - **[A]** 15 flags were declared on the clap struct and never consumed —
    accepted on the command line and silently ignored. Notably every one of the
    eight dry-run spellings is now ORed fail-safe, so `--dry-run` cannot be
    dropped by a code path that only checked one of them.
  - **[C]** 26 defects where machine-readable output was malformed or leaked
    Rust `Debug` formatting into what callers parse as JSON.
  - **[D]** 5 selectors that filtered part of the output but not the rest,
    leaving precomputed counters disagreeing with the rows they summarise.
  - **[E]** 8 cases where invalid input was accepted or crashed instead of
    being rejected — including workspace names containing `..`, which are now
    refused before any filesystem access rather than after.
  - **[Z]** 19 assorted correctness defects, including MCP state-directory
    resolution, which resolved relative to the process working directory
    instead of the config file's directory.

  These were found by `cargo install`-ing the published crate and driving every
  interface, not by the test suite: two MCP handlers had been wrong since they
  were written and had passing tests that only asserted `Ok`.


- **`build --push` fabricated a push** ([#210](https://github.com/paiml/forjar/issues/210)).

  With a network it printed `Push complete: 3 uploaded` and exited 0 having
  uploaded nothing; with no network at all it printed
  `push skipped: registry unreachable` and **still exited 0**. The target was
  `docker.io/app:latest` whatever the resource declared:

  ```console
  $ unshare -rn forjar build --resource img --push   # no network whatsoever
    registry: docker.io
    name: app
    tag: latest
    push skipped: registry unreachable (no Location header in upload response)
  $ echo $?
  0
  ```

  Five defects, each sufficient on its own to make the success line false:

  1. Transport failures were swallowed into a "skipped" line and `Ok(())`.
  2. The push target was re-derived from `name`/`version` with a different
     default (`app`/`latest`) than the build used, and split at the first `/`,
     so `myorg/app` parsed as registry `myorg`. `tag:` on an image resource was
     parsed and dropped entirely. The push now reuses the exact reference the
     build stamped into the image, parsed by
     `core::store::image_ref::parse_image_ref`.
  3. Success was gated on the presence of a `Location:` header. `docker.io` is
     a website: it answers the upload POST with a 301 to the marketing site,
     whose `Location` was taken as an upload session — the blob was PUT at a
     web page, which returned 200. The status code is now the gate (202
     Accepted), and Docker Hub resolves to `registry-1.docker.io`.
  4. The manifest was uploaded as a *blob* and never PUT to the tag, so even a
     fully successful run created no pullable tag. It is now PUT to the tag.
  5. `?digest=` was concatenated onto session URLs that already carry a query
     string (`?_state=…`), which every real registry rejects with
     `BLOB_UPLOAD_INVALID`.

  `Push complete` is now printed only after forjar re-reads the tag from the
  registry and confirms it resolves to the manifest just pushed; every other
  outcome is a non-zero exit. HTTP 401 is reported as what it is — forjar
  implements no registry credentials, so an authenticated registry is refused
  with a pointer to `--load` + `docker push` or `--far`. Anonymous-write
  registries push and verify for real (`docker pull` of the pushed digest
  succeeds).


## [1.12.3] - 2026-08-10

### Fixed

- **`apply` deployed stale content while reporting "unchanged"** when a file
  resource's `source:` file changed ([#206](https://github.com/paiml/forjar/issues/206)).

  `hash_desired_state` hashes resource *field strings*. For `content:` that is
  correct — the content **is** the field. For `source:` the field is a **path**, so
  editing the referenced file left the hash identical, `determine_present_action`
  planned `NoOp`, and apply skipped the resource:

  ```console
  $ echo VERSION-ONE > payload.txt && forjar apply -f repro.yaml --yes
  Apply complete: 1 converged, 0 unchanged.
  $ echo VERSION-TWO > payload.txt && forjar apply -f repro.yaml --yes
  Apply complete: 0 converged, 1 unchanged.
  $ cat /tmp/deployed          # -> VERSION-ONE   (stale)
  ```

  `--force` was the only workaround. For a tool whose contract is "converge to
  declared state", silently not converging while printing success is the worst
  available failure mode. Observed live in paiml/infra PMAT-204, where an edited
  reconciler script reported "converged" three times while the machine kept
  executing the previous copy.

  The planner now folds the **content hash** of the `source:` file into the
  desired state. The component is **appended**, and only for resources that
  declare `source:`, so no recorded hash for any other resource on any machine is
  invalidated. Path identity is preserved (same bytes at different paths still
  hash differently), and a source that appears or disappears now changes the hash
  rather than staying pinned at "unchanged".

  Note: source-based file resources will show one `Update` on the first apply
  after upgrading, as their hash gains the new component. That re-apply is
  convergent and expected.

### Added

- `contracts/source-content-identity-v1.yaml` — the **completeness** leg of
  `idempotent-apply-v1`. That contract asserts "differing hash always plans
  Update", which is sound but vacuous if the hash cannot differ when the deployed
  artifact differs. 7 falsification tests, including an end-to-end reproduction.
- `src/core/planner/tests_hash_source.rs` — 5 tests covering content change,
  determinism, path identity, source appearance, and non-regression of
  source-less resources.

## [1.12.2] - 2026-07-29

Four design defects, each one a place where forjar reported on something other
than the thing that would actually run. They were found by a design review of
1.12.1 rather than by a failing test, because in every case the test suite and
the CLI output agreed with each other and both were wrong.

### Fixed

- **`apply` treated a zero exit code as proof the work happened.** A task
  declaring `output_artifacts` whose command exited 0 without producing them was
  recorded as converged, and the state lock then asserted an artifact that was
  not on disk. Apply now verifies declared outputs exist on local machines
  before recording success, and names the missing ones when they don't.
- **The script was readable as its own stdin.** The transport feeds the
  generated script to `bash` on stdin, so a task command that itself reads stdin
  (`cat > f`, `read`, `xargs`) consumed the remaining script lines. The task
  half-executed and reported success, having silently eaten its own tail. Every
  script is now wrapped `{ ... } < /dev/null` at the one point where scripts are
  executed, so a command's stdin can never be the script.
- **`forjar prove` proved the unresolved config.** It read `config.resources`
  before template expansion, so a proof about conflict-freedom examined
  `${var}/out` rather than the path two targets would really write. Two targets
  that genuinely collide after expansion were reported as
  `[PASS] I3 conflict-freedom: [CHECKED] 2 targets disjoint`. `prove` now
  resolves first.
- **`forjar lock` hashed the unresolved config.** The lockfile therefore
  fingerprinted the template text rather than the values, so two configs that
  expand to different infrastructure could share a hash. `lock` now resolves
  before hashing.

## [1.12.1] - 2026-07-28

Three interface defects found by installing 1.12.0 from crates.io and driving
every CLI, MCP and LSP surface against a real project. None was visible from a
schema, a `tools/list`, or a handler test that only asserted "returns Ok".

### Fixed

- **MCP `forjar_plan` reported every resource as a pending change.**
  `ExecutionPlan::changes` carries EVERY resource with its action, NoOp
  included; `cli::plan` filters those before counting and the MCP handler did
  not. A fully converged project reported all 6 of its resources as pending
  while the CLI reported `0 to change`. It also included phony resources, which
  are goal-only.
- **MCP `forjar_status` returned no machines, ever.** It scanned the state
  directory for files with a `.json` extension; a machine's state is a
  DIRECTORY, `state/<machine>/state.lock.yaml`. The CLI printed
  `Machine: local (localhost)` for the same project.
- **`forjar lsp` was an unrecognized subcommand.** The language server is
  complete and has 80 passing tests, but no `Commands` variant dispatched it,
  so no editor could start it. Now wired and documented.

### Known

`core::webhook_server` implements an HTTP endpoint with 16 tests including live
socket accept/reject, but nothing starts it — there is no `forjar webhook`
command. Exposing a listening socket needs bind-address and authentication
decisions, so it is a design question rather than a wiring fix; tracked in
PMAT-200 rather than added unilaterally in a patch release.

## [1.12.0] - 2026-07-28

forjar can now **replace and ingest** a trivial Makefile. Getting there required
fixing five defects, four of which shared one shape: a signal that reported
success without ever consulting the world.

### Added

**`forjar make [GOALS...]`** — builds each goal and its transitive
prerequisites, and nothing else. `resolver::goal_closure` walks `depends_on`
upward; the result is downward-closed by construction, so a pruned config can
never execute against an unconverged prerequisite. That is the property that
makes goal selection safe where `--subset`/`--exclude` pattern filters are not,
and it is what `-r` never had: `-r` is exact-match with NO closure, so
`apply -r link` runs link and silently skips the compile step it depends on,
linking whatever objects happen to be on disk. That is `make -o`, not `make`.

**`phony: true`** — a make-style target that names an ACTION, not a file. It is
excluded from bulk apply and plan entirely, and runs unconditionally when named
as a goal. Goal-only is the only reading that preserves idempotency: "runs on
every apply" would propagate dirtiness through its whole transitive closure and
stop `plan` ever reaching "0 to change"; "phony prerequisites auto-run when
reached" is not convergent, because a `clean` that `build` depends on deletes
the outputs that make `build` stale, forever.

**`forjar import-makefile`** — ingests a single-makefile, non-recursive build by
joining two streams from one `make` invocation: `-p` gives structure with
UNEXPANDED recipes, `--trace` gives the expanded commands. The join key is
`(recipe file, recipe line, target)` — the target name is load-bearing, because
`build/main.o` and `build/util.o` both trace as `Makefile:14` when they share a
pattern rule.

Two measured hazards shaped the invocation more than the parser. An up-to-date
tree emits NO commands (`Nothing to be done`), so `-B` is mandatory or the
import yields structure with no commands for exactly the targets that matter.
And pattern rules only instantiate during goal resolution, so import is two
passes: enumerate names, then ask for them all by name.

Recipes emit one **subshell per logical line** (after folding backslash
continuations), reproducing make's per-line shell isolation exactly — so
`cd build && ./app`, an idiom far too common to refuse, imports faithfully.
Order-only prerequisites become `depends_on` edges and never `task_inputs`;
hashing a directory as an input is what made 1.11.0 an idempotency pump.

Recursive make, `.ONESHELL`, double-colon rules, VPATH and GNU make < 4.0 are
**refused with reasons, writing nothing**. An importer that silently
mistranslates is worse than none: its output looks like your build and is not
one.

### Fixed

**`forjar check` reported `pass` for every resource, unconditionally** — for
every resource type, since at least 2026-02-27. Verified on the published
1.11.1 binary against a config that had never been applied, in an empty
directory: `2 pass, 0 fail, exit 0`. The cause was a protocol mismatch, not a
missing comparison: generators emitted their verdict as a stdout marker
(`<test> && echo exists || echo missing` — a branch whose arms are both `echo`
always exits 0) while the consumer read the exit code, and nothing anywhere
parsed the markers. `apply --check` shares the path, so its documented
"exit 2 = changes needed" was unreachable too.

The fix cannot live at the codegen boundary: the same marker means opposite
things depending on desired state — for `state: absent`, `missing:` IS
convergence. All 17 generators now report through `resources::verdict`. Also
corrected while converting: `service` asserted a fixed "active AND enabled", so
a `state: stopped` service would have become a permanent failure; gpu's rocm
path did `echo missing; exit 0`; a model checksum MISMATCH reported pass — the
most dangerous case, since the file exists and looks fine.

**24 templatable `Resource` fields were never resolved**, including
`task_inputs` — the field 1.11's entire incremental-build release is about,
while its sibling `output_artifacts` was resolved. A config that templated its
inputs got `Apply complete: 0 converged, 1 unchanged` over a stale artifact:
precisely the failure 1.11 shipped to eliminate. Also `scatter`/`gather` (spliced
into executed shell), `state` (selects the absent/directory/symlink branch), the
six `overlay_*` fields that configure the fleet's overlay IPs, and `stages`.

**`forjar destroy` executed unresolved templates** — generating
`rm -rf '{{params.x}}/...'` against a literal path, reporting success while the
real resource survived and its lock entry was removed. Third code path to make
this mistake. **And it RAN builds instead of removing them**: task, build and
wasm_bundle ignore `state`, so converging them to `absent` executed the command
— running a build or a deploy as the way of "removing" it.

**A selector matching nothing is now an error.** `apply -r <typo>` printed
`0 converged, 0 unchanged` and exited 0; in CI, where the exit code is often the
only signal read, a typo'd targeted apply looked like a completed deploy.

### Guards against recurrence

Both guards are constructed so that a future addition is covered without anyone
remembering to update them:

- `no_resource_type_generates_an_unfailable_check_script` EXECUTES each
  generated script against a real filesystem. Asserting on script TEXT is what
  let the check defect live for months — the text was always plausible.
- `every_string_field_on_resource_is_template_resolved` REFLECTS over the
  serialised `Resource` to discover which fields accept a string. A hand-written
  list of fields to check has the same failure mode as the hand-written list of
  fields to resolve.

Contract: `contracts/build-semantics-v1.yaml` (L3, 9 falsification tests).

### Known differences from make

- **Shell options.** forjar wraps a `command:` in `set -euo pipefail`; make sets
  none. Imported recipes restore make's semantics per line. An earlier draft of
  this entry called the difference "strictly stricter — it surfaces errors make
  swallows"; dogfooding the built binary falsified that. Under pipefail
  `seq 1 100000 | head -1` exits 141 on SIGPIPE where make returns 0, and
  `cmd | head` is a stock Makefile idiom, so the claim described a working build
  becoming a failing one as a safety improvement. A hand-written forjar
  `command:` still runs under `set -euo pipefail`.
- A `-` prefixed recipe line (ignore errors) imports as `... || true`. `--trace`
  strips the prefix, so it is read from the make database instead.
- A real file target that depends on a `.PHONY` target is **refused**: make runs
  the phony prerequisite when it reaches it, goal-only phony cannot, and the
  imported config would build without the action ever running.
- `include`, `$(shell …)` and `$(wildcard …)` are resolved by make before the
  import sees them, so their values are frozen at import time.
- Staleness is BLAKE3 content, not mtime: `touch` does not trigger a rebuild,
  and recompiling to identical bytes correctly does not relink.
- The staleness probe runs on the controller and skips remote resources rather
  than hashing the wrong host, so `forjar make` is a build system for LOCAL
  targets.

### What this release does NOT fix

v1.12 does not make the three read paths agree; it makes each one honest about
the level it observes. `check` is existence/state level — `rm build/demo` now
fails it, but editing a file's content in place does not. `plan` is config-hash
plus the build probe. `drift` remains the only content-level comparison.
Measured: tamper with a file resource's content and check says `1 pass`, plan
says `0 to change`, drift says `Drift detected`. Raising check to content level
means every generator hashing its artifact — a feature, not a bug fix.

Also outstanding, now recorded as `known_gaps` in the contract rather than left
implicit: the transport writes the script to bash's stdin, so a task that reads
stdin consumes the rest of its own script (pre-existing); the bashrs determinism
gate rejects idioms like `date +%s` at apply time, so such a Makefile imports
cleanly and then cannot run; and order-only edges participate in propagation
because there is no `order_only` field.

## [1.11.1] - 2026-07-27

### Fixed — two defects in 1.11.0, found by dogfooding it

**Directory `output_artifacts` created an idempotency pump.** Hashing a
directory's *contents* meant the canonical translation of make's `| build`
order-only prerequisite — `output_artifacts: ["build"]` — went stale the moment
the next rule wrote into it. Observed: apply #1 converged, apply #2 reported
`stale — output artifact modified` and **re-ran the entire graph**, and only
apply #3 settled. That violates `f(f(x)) = f(x)`, forjar's core idempotency
contract.

A directory artifact is now identified by **existence**, never by contents. Its
contents are the products of *other* rules; they are not the identity of the
rule that created it. Files declared alongside a directory are still hashed.

**The read paths were blind to the staleness `apply` acts on.** `planner::plan`
forwarded an EMPTY probe map, so after `rm build/demo`:

```
forjar plan  -> Plan: 0 to add, 0 to change, 0 to destroy, 3 unchanged
forjar check -> Check: 3 pass, 0 fail, 0 skip
forjar drift -> No drift detected
forjar apply -> stale — output artifact missing ... rebuilt
```

A planner that cannot predict its own apply is worse than one that is merely
conservative. `plan` now probes, so `plan`/`drift`/`observe` and `apply` give
one answer. `plan_with_probes` remains pure for unit tests.

### Known limitation

`forjar check` still over-reports. Its generated scripts echo a marker
(`task=completed` / `task=pending`) but exit 0 either way, and the CLI grades on
process success — so `check` currently means "a shell ran", not "the resource is
converged". Fixing it touches all 14 resource generators and changes what
`check` means for non-build resources, so it is deferred rather than rushed into
a patch release.


## [1.11.0] - 2026-07-27

### Added — incremental builds: forjar now plans from the world, not just the config

Until now forjar decided what to do by hashing the *desired config*. A task whose
`task_inputs` had changed on disk hashed identically as a desired state, so the
planner returned `NoOp`, the executor never ran, and forjar printed
`Apply complete: 0 converged, N unchanged` over a **stale artifact**. That is the
worst failure mode a build tool has: a wrong binary under a green summary.

The pre-existing `cache:` / `task_inputs` machinery could not fix it.
`check_task_input_cache` ran inside `apply_one_resource`, i.e. *downstream* of a
planner that had already said `NoOp` — structurally able to *suppress* work,
never to *schedule* it.

**What changed**

- New `core::task::probe`: before planning, forjar hashes each resource's
  declared `task_inputs` and `output_artifacts` and hands the result to the
  planner. The planner stays **pure** — it never touches the filesystem.
- A converged resource is now re-run when its inputs changed, an output artifact
  is missing, or an output was modified out of band. `rm build/demo` rebuilds;
  previously it reported `unchanged`.
- **Change propagation**: a rebuilt prerequisite now invalidates its dependents.
  `depends_on` was ordering-only, so a rebuilt object file left the link step
  converged and the binary stale. One forward sweep over the topological order.
- `output_hash` is now recorded alongside `input_hash`.

**Fixed along the way**

- I/O hashing resolved paths against `state_dir.parent()`, not `working_dir`.
  Since builds declare paths relative to their project root, every relative path
  hashed as absent — which silently disabled caching whenever `--state-dir` was
  relative. Added `hash_outputs_in(artifacts, base_dir)`.
- Hash tracking no longer requires `cache: true`. Tracking is what makes
  correctness possible; `cache` remains the switch for *skipping* work.

**Verified against `make`** on a 3-target C project: clean build, true no-op
re-apply, minimal rebuild on edit (2 of 3 targets — not rebuild-everything),
artifact restore after `rm`, and identical program output to `make` across
multiple source mutations.

### Fixed — `forjar drift` reported permanent false positives on templated resources

`drift` compared **raw** config resources against state the executor had stored
from **resolved** ones, so anything containing `{{params.*}}` drifted forever.
For `type: task` the state query is `echo "command=<command>"`, so the lock held
the resolved command while the probe regenerated the literal template.

This was not cosmetic: the apply-time drift gate is **global**, so one
self-drifting resource blocked every *targeted* apply on that machine. Downstream
fleets were running `forjar apply -t <tag> --no-tripwire` because of it.

This class had already appeared twice (planner FJ-154; drift), and `destroy`
still had it — so resolution now lives in exactly one place,
`resolver::resolve_or_fallback` / `resolve_all`, rather than being re-derived per
call site.

### Security

- `cargo update -p crossbeam-epoch` 0.9.18 → 0.9.20, clearing **RUSTSEC-2026-0204**
  (invalid pointer dereference in `fmt::Pointer` for `Atomic`/`Shared` when the
  underlying pointer is invalid). Transitive via `rayon` → `sysinfo`/`bashrs`.
  Lockfile-only; pre-existing, not introduced by this release, but a release
  should not ship a known advisory.

### Known limitations

forjar is **not** a general-purpose build system and this release does not claim
to be one. Specifically:

- Staleness is **content-hash** based, not mtime. `touch` alone does not trigger
  a rebuild — timestamp-only stamp-file idioms do not carry over, and
  round-trip tests against `make` must mutate content.
- Probing is **controller-local**. Resources targeting remote machines are not
  probed and keep the previous config-hash behaviour, rather than hashing the
  wrong host's files.
- No pattern rules, no `$@`/`$<` automatic variables, no `make <goal>` target
  invocation, no `.PHONY`. Deferred deliberately.


### Changed — copia delta is now TRUE ROLLING delta (the real fix)

forjar's large-file provisioning delta was fixed-block: a 1-byte insertion made
every later block differ, forcing a full re-transfer. It now computes a **true
rolling delta** via the copia crate (`copia::CopiaSync::delta` matches blocks at
ANY byte offset), so an insertion/deletion reuses the unchanged bulk of the file.

The elegant part: **no copia binary is staged on the receiver.** The receiver
reports a `copia::Signature` computed with `od`+`awk` (the Adler weak checksum,
verified bit-for-bit against `copia::RollingChecksum`) and `b3sum` (blake3 strong
hash) — all universal tools; forjar does the rolling match locally with the library.
A checksum disagreement (e.g. busybox) can only degrade to all-literal (correct
output), never corrupt — the strong hash and the whole-file blake3 are re-verified
before the atomic rename. `copia-provisioning-v1` gains FALSIFY-COPIA-005..007.


### Security — copia provisioning hardening (copia-provisioning-v1)
Fixes 5 defects a 6-lens quorum found in the generated remote delta-sync shell
(`src/copia`): perms (chown/chmod) now run on the temp file **before** the atomic
rename (closing a world-readable window for 0600 secrets); literal payloads stream
via a base64 **heredoc** (no `echo` ARG_MAX blowup); the reconstructed file's
**blake3 is verified** before commit; every interpolated path/owner/group/mode is
**shell-quoted** (injection guard); and a **cleanup trap** prevents temp-file litter.

### Added — 33 verified Lean 4 proofs (6 contracts to L4)
forjar's first Lean proofs: `blake3-state`, `dag-ordering`, `recipe-determinism`,
`execution-safety`, `codegen-dispatch`, `overlay-interface` each gain a machine-checked
proof of their decidable core (0 `sorry`), with honest verification_summary
(l4_lean_proved for the pure core, l4_not_applicable for genuine I/O).


### Added — Provable IaC: `forjar prove` invariant ladder (provable-iac-v1)

`forjar prove` is enhanced from a convergence proof into a **pv-style L1–L5
provability report over the forjar.yaml itself** — the honest analog of
`terraform validate` with machine-checked validators (NOT "safe to apply": the
remote shell that mutates the machine is outside the trusted computing base).

- **Three-state assurance** (never collapsed): `PROVED` (a theorem transfers to
  this config), `CHECKED` (a Kani-verified decision procedure ran and found
  nothing), `UNKNOWN` (an opaque/imperative resource the analysis can't see through).
- **Structural invariants** added alongside the existing convergence proofs:
  I2 dependency-completeness, I3 conflict-freedom (target-namespace disjointness),
  I6 protected/blast-radius, I9 input-purity (advisory) — plus a stable,
  order-independent `plan-hash` (the artifact `apply` will bind to).
- **No vacuous green**: any `command`/`cron`/`script`/`recipe` resource downgrades
  the invariants it touches to `UNKNOWN` — the gate never reports safe where it
  cannot see (a real risk this fleet's exec-heavy configs surface).
- **HARD invariants** (I1/I2/I3/I6) block apply on falsification; advisory ones warn.
- Backed by `contracts/provable-iac-v1.yaml` (6 falsification tests + a Kani-verified
  conflict-detector, `provable-iac-kani-001`); quorum-validated design in
  `docs/specifications/provable-iac.md` (6 world-class lenses).


### Added — `overlay_interface` resource type (FJ-035)

A new first-class resource type that provides a DNS/DHCP-independent fleet
overlay natively, replacing the `machines/fleet-hosts` shell installer. A
machine declares `type: overlay_interface` with `overlay_ip: "10.42.0.11/24"`
and forjar idempotently binds the static secondary IP on the default-route NIC
(auto-detected, or an explicit `overlay_iface`) and installs a self-healing
systemd `service` + `timer` — plus a NetworkManager dispatcher hook where NM
owns the NIC. Optional `overlay_hosts` (managed `/etc/hosts` block) and
`overlay_firewall` (ufw allow the /24) sub-features.

The implementation reproduces the validated self-heal mechanism exactly,
including its three hard-won anti-regressions: the service is a plain
`Type=oneshot` (never `RemainAfterExit=yes`), the timer uses
`OnCalendar=minutely` (never `OnUnitActiveSec`), and apply `daemon-reload`s then
**restarts** both units so a unit-content upgrade takes effect without a reboot.
`overlay_ip` / `overlay_iface` are strictly validated and every interpolation is
shell-injection hardened.

## [1.6.2] - 2026-06-13

### Fixed — dogfood QA findings (#177, #178, #179)

The new `dogfood` QA skill (run against v1.6.1) surfaced three
low-severity issues, all fixed:

- **`forjar check` gains `--state-dir`** (#178, #182): `check` was the
  only state-reading subcommand without it (`apply`/`destroy`/`drift`/
  `status`/`undo`/`undo-destroy`/`lock-verify`/`history` all have it), so
  a stack applied to a custom state dir couldn't be checked against it.
  `check` now also reports whether each resource is recorded in state
  (`! <res> — not recorded in state`; `"in_state"` in `--json`).
- **4 stale example configs now validate** (#179, #181): `agent-deployment`,
  `dogfood-gpu-training`, `dogfood-outputs`, and `multi-agent-fleet`
  failed `forjar validate` (unknown fields, missing `sudo: true`); fixed,
  and a new `examples-validate` CI gate + `tests/examples_validate.rs`
  prevent regressions (45/45 examples now validate).
- **README C9 dependency claim corrected** (#177, #180): the falsifiable
  claim said "<20 deps (17 runtime + 1 build)" but its own verify command
  reported 30 runtime deps; restated to the accurate 30 (27 always-on +
  3 optional: age/wasmi/dhat) + 3 build, and the comparison-table cell
  updated to match.

### Added

- **`dogfood` Claude Code skill** (#176): contract-first, read-only
  exhaustive QA — rebuild+install, full command grid, prove claims
  C1–C10 and the 10 `contracts/` against a sandboxed `/tmp`-only local
  stack, safe apply→reapply→destroy→undo lifecycle, loud-failure
  injection, `dist --verify` self-test, GO/WARN/FAIL verdict.

## [1.6.1] - 2026-06-13

### Fixed — new-code audit of the v1.6.0 changes (#165)

A focused audit of the ~10.6k lines merged for v1.6.0 (the fix/feature
implementations themselves, which the original bug-hunt predated) found 9
regressions/gaps, each double-refuted; all fixed:

- **Lock-acquire livelock (regression, #169):** the v1.6.0 `O_EXCL`
  rewrite of `acquire_process_lock` could spin at 100% CPU when a
  stale-but-undeletable lock persisted (read-only mount / cross-UID
  sticky-bit dir). The loop is now bounded (5 attempts, 50ms backoff) and
  propagates a clear error instead of looping; the stale-lock reap re-reads
  and byte-matches the dead-PID content before unlinking, so it can't
  delete a concurrently-acquired fresh lock (TOCTOU); and the transport
  timeout now spawns children in their own process group and kills the
  group gated on a worker-done flag, eliminating a PID-reuse kill of an
  unrelated process.
- **Shell-escape gaps (#166):** the v1.6.0 escaping sweep missed
  `mount.rs` mounted/unmounted echo labels and `file.rs` source-read /
  unsupported-state error messages — config-derived values are now
  escaped there too.
- **Planner/executor (#167):** `moved:` collision checks now also run
  *after* recipe/resource expansion (a `to` colliding with an expanded
  recipe key was previously missed); a failing `pre_apply` hook is no
  longer re-executed under `--retry` (the v1.6.0 Skipped→Failed change had
  made it retryable) via a `retryable` flag on the failed outcome.
- **Coverage demotion (#168):** L3–L5 promotion is now recency-aware —
  a failing run at the same config hash demotes the resource (failures are
  now persisted), instead of an old passing record surviving forever.
- **Tier-2 verify (#168):** `--verify-containers` now honors a custom
  `dist.checksums` filename (the offline shim previously hardcoded
  `SHA256SUMS`, silently skipping verification for any other name).

## [1.6.0] - 2026-06-13

### Added

- **L3–L5 test-coverage persistence** (#155, FALSIFICATION-REPORT E9):
  `forjar test coverage` now reports beyond L2. Convergence/mutation/
  preservation runs append hash-stamped results to a `test-coverage.jsonl`
  log in the state dir; `cmd_test_coverage` reads them back and promotes
  each resource to the highest passing level whose `config_hash` still
  matches the resource's current desired-state hash — a changed resource
  falls back to its static L0–L2 level (no stale high-water marks). New
  `core::store::coverage_persist` + `cli::coverage_promote`.

### Security / Fixed — 28-defect deep audit (#154)

An adversarial bug-hunt (8 fault-dimension finders, every finding
double-refuted) surfaced 28 confirmed production defects; all are fixed:

- **apply no longer reports success on real failures** (#157): a failed
  `pre_apply:` hook now fails the resource (was reported `Skipped`, apply
  exited 0, dependents ran, rollback was skipped) on the sequential path;
  OCI registry push now checks HTTP status via `curl --fail-with-body`
  (401/404/413/5xx were reported as successful pushes); the coverage
  promotion gate distinguishes "llvm-cov absent" (advisory pass) from
  "llvm-cov ran and failed" (gate failure).
- **Shell-injection hardening** (#161): new `core::shell_escape::sh_squote`
  + identifier validators route every resource-handler data field through
  proper single-quote escaping. Fixes unescaped/unquoted interpolation in
  `build` (arbitrary command over ssh), `github_release` (repo/tag command
  substitution), `task`, `network` (ufw), the binary-cache rsync path, and
  the file/mount/package/cron/docker/model handlers.
- **Concurrency & resource leaks** (#159): mutation-runner sandbox dir now
  uses a process-wide atomic sequence (the #141 race, unpatched in the
  sibling); `acquire_process_lock` is now atomic via `O_EXCL` create_new
  (was a TOCTOU letting two `apply` runs both win); transport timeout now
  kills+reaps the child (was leaking a thread + orphan process); stdin-write
  failure reaps the child across all 7 transports (was leaking zombies);
  container build cleans up via RAII guards on every error path.
- **Storage integrity** (#158): OCI base-image blob paths validate the
  `sha256:<64-hex>` digest (a `..`-bearing digest allowed arbitrary
  read/write); state encryption writes atomically (temp+rename, was an
  in-place truncate that corrupted state on a mid-write crash); `lock
  defrag` refreshes the BLAKE3 `.b3` sidecar (was bricking the next apply's
  integrity check).
- **Planner/executor correctness** (#160): planner and `refresh-only` now
  resolve secrets with the same provider config the executor uses, ending
  a perpetual spurious-Update idempotency violation; the rolling-deploy
  `max_fail_percentage` gate uses integer math (was `as u8`-truncated at
  the boundary); `moved:` blocks reject collisions/chains at validate time
  (were silently overwriting lock state).
- **FAR archive + parser hardening** (#156): FAR decode bounds the
  manifest-length and chunk-count allocations from attacker-controlled
  headers (was unbounded → OOM/abort); the RFC-3339 and duration parsers
  validate ranges and use checked arithmetic (out-of-range month/day and
  multibyte/overflow inputs previously panicked).

## [1.5.0] - 2026-06-13

### Added

- **`forjar dist --verify` — Tier 1 static installer verification**
  (#146, FJ-3607/F-3609, Phase D of spec 25): generates artifacts to a
  temp dir and verifies `sh -n` parse, zero bashrs lint errors
  (in-process via the existing purifier wrapper), required
  checksum/arch-detection snippets, and download-URL structure.
  A deliberately broken asset template fails verification with a
  non-zero exit (F-3609). Tier 2 container execution is a follow-up.
- `forjar schema` now emits the `dist:` property block (mirrors
  DistConfig/targets/homebrew/nix, with a keep-in-sync pin test) —
  the spec claimed this existed; now it does (#146).
- `dist.source` validation: values other than `github_release`
  (local/url/s3) return a clear "not yet supported" error instead of
  generating artifacts with broken URLs (#146).

### Fixed

- **Coverage workflow de-flaked** (#147, closes #141): sandbox dirs in
  `run_convergence_test` were named from a wall-clock nanosecond read;
  concurrent threads on coarse-tick runners collided, and the first
  finisher's cleanup deleted the sibling's working dir mid-cycle
  (reproduced 32/240 trials). Names now include a process-wide atomic
  sequence — also hardens parallel `forjar check` in production.
- Release cargo cache keyed by runner image (#145): v1.4.4's
  x86_64-gnu leg failed linking 24.04-cached objects (glibc 2.38
  `__isoc23_*` symbols) on the new 22.04 baseline runner.

### Changed

- +69 lib tests closing the worst CLI coverage gaps (apply modes,
  canary/rolling fleet ops, infra dispatch, apply variants, check
  blocks, wave outcomes) — suite now 12,205 tests (#148).
- Spec 25 status reconciled from PROPOSED to per-phase reality
  (A-C implemented, D Tier 1 implemented, Tier 2 pending) (#146).

## [1.4.4] - 2026-06-12

### Fixed

- **`install.sh` works end-to-end** (#143) — verified live against the
  v1.4.3 release. The curl installer previously failed on every
  platform: wrong extraction path (archives contain a directory),
  unexpanded `~` fallback dir, hard dependency on a SHA256SUMS asset no
  release carried, `example.com` placeholder URLs, and a post-install
  version check that reported any pre-existing PATH binary. Generator
  now emits `$HOME`, directory-aware extraction, per-asset `.sha256`
  fallback, `"$DEST/$BINARY"`-anchored verification, `--prefix`
  traversal rejection, and lints clean (bashrs 16 errors → 0).
- **gnu binaries run on older distros again**: release builds moved to
  ubuntu-22.04 (glibc 2.35 baseline) — 24.04-built binaries demanded
  glibc ≥ 2.38.
- Regression tests pin the fixes for #85, #86, #88, #90 (#140); 15
  stale issues closed with evidence — open issues went from 18 to 1.
- Six F-grade files refactored to A-/B+ (#142, closes #116): zero
  F-grade files repo-wide; strict TDG pre-commit enforcement can be
  re-enabled via `pmat hooks refresh`.

### Added

- `binary-release.yml` uploads a combined **SHA256SUMS** asset per
  release (backfilled to v1.4.0/1/3); nightly **tag/release parity
  check**; all 8 historical tags now have GitHub releases with
  CHANGELOG-sourced notes, and v1.4.0/v1.4.1 received backfilled
  binaries.
- `tests/install_sh_parity.rs`: committed installer is byte-equal to
  generator output; workflow asset naming matches installer
  expectations.
- README documents the binary install path (installer one-liner,
  manual verify, cargo-binstall).
- `forjar dist` resolves **real checksums/versions** for Homebrew/Nix
  artifacts (#139, PMAT-080/F-3608/F-3610): `--version` + offline
  `--checksums-file`, hard errors instead of `PLACEHOLDER_CHECKSUM`.

## [1.4.3] - 2026-06-12

### Fixed

- **Three user-input-reachable panics** (#132, process aborts under
  `panic = "abort"`):
  - `unquote()` in when-expression evaluation sliced `&s[1..0]` for a
    lone quote character — `when: 'x == "'` panicked at plan time.
  - Secret-lint redaction byte-sliced `&matched[..12]` mid-UTF-8
    (e.g. `sshpass -p пароль`); now char-boundary-safe via the new
    shared `core::strutil` helpers, also adopted by `graph_svg`/`sbom`.
  - `forjar pin --check` sliced `&locked_hash[..16]` on hand-editable
    lockfile data; short/corrupt hashes no longer panic.
- **Auto-commit escaping its repository under git hooks** (#134, #137).
  forjar's git subprocesses inherited `GIT_DIR`/`GIT_WORK_TREE`/… which
  git exports to hook children, so `forjar apply` with `auto_commit`
  inside a git hook committed to the *hook's* repository. All git call
  sites now construct commands via the new `core::gitenv` module, which
  scrubs the nine repo-discovery variables.
- **Release pipeline repaired** (#131). The `Cargo.lock` version bump
  that every v1.4.x tag was missing is committed; a new CI
  `lockfile-preflight` job (`cargo package --locked --no-verify`) makes
  a stale lock fail PR CI instead of the tag; a committed dangling
  symlink (`.claude/worktrees/provable-contracts`) that broke
  `cargo package` on clean checkouts is removed; `.pmat-work/` and
  `.claude/` are excluded from the crate tarball.
- **Security Audit green again** (#131, closes #104, #98). Scoped
  cargo-deny `[[licenses.exceptions]]` for `libbz2-rs-sys` (SPDX
  `bzip2-1.0.6`); audit had been red on main since 2026-04-25.

### Added

- **Provable contracts for IaC convergence** (#136, closes #97):
  `idempotent-apply-v1` (converged lock ⇒ NoOp plan; f(f(x)) = f(x)),
  `plan-apply-equivalence-v1` (plan's predicted action set equals
  apply's executed set), `destroy-undo-roundtrip-v1` (undo restores the
  prior generation byte-for-byte) — 9 new `binding.yaml` entries, 22/22
  bound under `BindingPolicy::AllImplemented`, with `debug_assert!`
  call-sites and unit tests.
- **mdBook built in CI** (#135): new `docs.yml` builds the 102-chapter
  book with a SUMMARY.md resolution check; `tests/doc_cli_parity.rs`
  asserts all 154 CLI subcommands are documented; new CLI reference
  appendix documents 22 previously-undocumented commands; fixed
  `forjar completions` → `forjar completion` and stale MSRV/CLI counts.

### Changed

- **GitHub Releases are now created on hosted runners** (#131):
  `binary-release.yml` triggers on `v*` tag pushes, idempotently creates
  the release, and uploads the 4 Linux binaries — no self-hosted
  dependency in the critical path. Asset naming standardized to
  `forjar-<x.y.z>-<target>.tar.gz` (no `v` prefix) across both release
  workflows, matching homebrew patching and `install.sh`.
- Removed dead `provable-contracts` checkout/symlink/`pv codegen` steps
  from all 13 workflows (#131, #133) — `src/generated_contracts.rs` is
  git-tracked and `aprender-contracts` resolves from crates.io
  (closes #104's original cause; refs #112, #113).

## [1.4.2] - 2026-05-06

### Fixed

- `apply --force` now distinguishes "forced re-converge of an
  already-converged stack" from "legitimate re-converge after drift"
  in the apply summary (#129). Closes the gap that made claim **C3**
  (idempotency) unobservable through `--force`: a forced re-apply of
  a fully-converged stack used to print `N converged, 0 unchanged`,
  identical to a real drift-recovery run.

  When `--force` is used, the summary now adds:
  - **Text mode:** a yellow `note: --force re-ran N resource(s) the
    lock reported as unchanged (M actual change(s), N forced no-op(s))`
    line. `M = 0` is the C3-PASS demonstration.
  - **JSON mode:** new `forced_noop_count` and `actual_changes` fields
    in `summary{}`.
  - **Runtime contract:** `debug_assert!(forced_noop <= converged)` —
    aborts a debug build on planner / executor disagreement.

  Provable contract: `contracts/apply-summary-distinguishability-v1.yaml`.
  Integration test: `tests/test_fj129_force_distinguishability.rs`
  exercises all four step shapes from the contract's proof obligations.

  Surfaced downstream in [paiml/iac-from-zero](https://github.com/paiml/iac-from-zero)
  — the Coursera companion course had to drop `--force` from its
  C3 idempotency CI assertion to make the claim observable. With this
  fix, the demonstration works through `--force` too.

## [1.4.1] - 2026-05-02

### Fixed
- `apply_apt_latest` (`state: latest`) now tolerates `apt-get update` partial failures via `|| true` (Refs PMAT-161). Real hosts routinely have one or two unreachable third-party PPAs, masked PackageKit units, or stale arm64 entries on x86_64 boxes that make `apt-get update` exit non-zero even when the repos we actually care about refreshed cleanly. The subsequent `apt-get install` still fails loud if the requested package can't be resolved, so the `dpkg -l '^ii '` postcondition is preserved. Matches canonical Dockerfile / Ansible practice. Discovered when applying `state: latest` for `docker-ce` on lambda-labs (broken `mozillateam`, `obsproject`, etc. PPAs).

## [1.4.0] - 2026-05-02

### Added
- `state: latest` for the apt package provider (#125, Refs PMAT-161). Validation already accepted `latest` for Package types but `apply_script()` fell through to the unsupported arm, making it a no-op. The new `apply_apt_latest()` runs `apt-get update -qq` then `apt-get install -y -qq <pkgs>`, which installs missing packages or upgrades to the newest available version (no-op if already current). Closes the gap that made `apply_apt_present` (presence-only `dpkg -l` guard) unable to express "always latest" — adding `version:` to YAML was a no-op once a package was already installed at any older version. Postcondition verified via `dpkg -l "$pkg" | grep -q '^ii '` for each requested package.

## [1.3.0] - 2026-04-25

### Added
- `forjar reseal` recovery subcommand for re-creating sidecar BLAKE3 integrity files (#118, #119)
- Contract trait enforcement expanded from 7/13 to 13/13 implementations
- `pv codegen` contract macros for build-time generation (Refs PMAT-120)
- Contract call-site instrumentation for `hash_data` + `execute_isolated` (Refs PMAT-122)
- `vendored-openssl` feature flag for cross-compilation reliability (Refs PMAT-067)
- AllImplemented enforcement policy — build now fails on contract gaps
- Sovereign-CI self-hosted runner adoption with PR authorization gate
- Nightly Criterion benchmarks via reusable workflow

### Changed
- Migrated from archived `provable-contracts` → `aprender-contracts` (#117, Refs PMAT-163)
- Bumped major dependency versions: `aprender-contracts(-macros) 0.30 → 0.31`, `bzip2 0.5 → 0.6`, `toml 0.8 → 1.1`, `criterion 0.5 → 0.8` (dev-dep)
- `cargo update`: tokio 1.50 → 1.52, indexmap 2.7 → 2.14, regex 1.x → 1.12, openssl 0.10.x → 0.10.78, async-trait 0.1.x → 0.1.89, plus dozens of compatible bumps across the tree
- Replaced deprecated `criterion::black_box` with `std::hint::black_box` in benches
- `pmat repo-score` compliance improved from 79.0 → 91.5
- README: added Features section, docs.rs badge, cookbook link, CI/crates.io badges, MSRV badge corrected to 1.89.0
- `.gitignore`: added `.claude/` (Claude Code session state) so it doesn't block clean publishes

### Fixed
- Sidecar BLAKE3 errors now propagate instead of being silently swallowed (#118, #119)
- Removed hardcoded `/mnt/nvme-raid0` path from `.cargo/config.toml` (#109, #110)
- Doctor SSH test handles missing `ssh` binary in CI containers
- `generate_installer` complexity reduced for CB-200 compliance (Refs PMAT-131)
- `generated_contracts.rs` is now a build artifact (gitignored, replaced 5858-line stale stub)
- 11 silently-ignored CLI flags now emit warnings
- `ingest_state_dir` errors are logged instead of silently discarded
- Security advisories: `tar 0.4.45` (RUSTSEC-2026-0067/0068), `rustls-webpki 0.103.10` (RUSTSEC-2026-0049)
- Contract-trait enforcement test added (provable-contracts §23)
- Parser whitelist now recognizes top-level `dist:` field — previously `forjar fmt → forjar validate --strict` failed and many commands logged spurious "unknown field 'dist'" warnings against dist-aware configs
- Race condition in `cli::colors` tests serialized via per-module `Mutex` — global `NO_COLOR` atomic could be flipped by a parallel test mid-assertion, causing intermittent CI failures

### Security
- Updated multiple deps for RUSTSEC-2026-{0007,0009,0041,0044-0049,0067,0068}
- `deny.toml`: explicit advisory ignores documented with reason + review date
- `RUSTSEC-2026-0104` (rustls-webpki CRL panic) acknowledged with mitigation note

## [1.2.1] - 2026-03-13

### Added
- `forjar dist` command and full release pipeline (FJ-3600)
- `github_release` resource type for nightly binary installation (FJ-034)
- WASM plugin runtime via `wasmi` (FJ-3404, #80)
- Watch daemon for filesystem-driven re-apply (FJ-3102)
- `aarch64-linux-gnu` to nightly build matrix
- All competitive feature gaps implemented (#77-#84)
- Refactored 26 oversized files under 500-line limit (Refs PMAT-029, PMAT-056)

### Fixed
- Vendor OpenSSL handling for cross-compile (later made opt-in via feature flag in 1.3.0)
- Template parameter resolution in `github_release` resource fields (Refs FJ-034)
- Asset filename preservation in `github_release` download
- Pre-apply drift check now passes machine context for container transports (Refs PMAT-058)

## [1.2.0] - 2026-03-10

### Added
- `forjar dist` command family (FJ-3600): generate distribution artifacts from YAML config
- 7 artifact generators: shell installer, Homebrew formula, cargo-binstall, Nix flake, GitHub Action, deb, rpm
- DistConfig type system with per-target libc variant support
- macOS targets (x86_64-apple-darwin, aarch64-apple-darwin) in release pipeline
- `cargo binstall forjar` support via `[package.metadata.binstall]`
- `.github/actions/setup-forjar` composite action for CI consumers
- `install.sh` at repo root for `curl | sh` installs
- `flake.nix` at repo root for `nix run github:paiml/forjar`
- Automated Homebrew tap publishing with real SHA256 checksums on release
- 56 Popperian falsification tests for dist generators
- `dist-forjar.yaml` — dogfood config for forjar's own distribution

## [1.1.1] - 2026-03-04

### Fixed
- Refactored 3 dispatch functions below TDG Grade A complexity threshold (CB-200)
- Removed 23 unwrap() calls from production code (kaizen RUST-UNWRAP-001)
- Fixed clippy warnings when building without encryption feature
- Pinned GitHub Actions reusable workflow to SHA (CB-953)

### Changed
- Made `age` encryption crate optional via `encryption` feature flag
- Reduced prod transitive dependencies from 305 to 253 (CB-081)
- Added `.pmat.yaml` with CB-954 suppression for `secrets: inherit`

## [1.1.0] - 2026-03-03

### Added
- Features #164-#166: Complexity analysis, impact analysis, drift prediction CLI commands
- Chapter 17: Operational Intelligence in the forjar book
- Chapter 18: Supply Chain Security & Resilience in the forjar book
- 7 new cookbook recipes (79-85) with A-grade quality scores
- 500+ new tests across 21 test files for 95%+ line coverage
- 3 cargo run examples: complexity, impact, drift prediction

### Fixed
- 5 stale entries in v2 spec falsification audit log (PMAT-042 through PMAT-046)

## [1.0.0] - 2026-03-01

### Added
- 163/163 v2 spec features complete
- Reproducible binary builds (FJ-095)
- Formal verification proofs: Kani + Verus
- State safety with BLAKE3 integrity chains
- MLOps/DataOps resource types (model, dataset, pipeline)
- Agent infrastructure (pull-based, registry, SBOM)
- Post-quantum signing (ML-DSA-65)
- GPU container support (NVIDIA + ROCm)
- Store system: content-addressable with GC
- Recipe system with expansion and validation
- 8000+ unit tests, 95%+ line coverage

## [0.2.0] - 2026-02-24

### Added
- SSH transport with batch mode and connection pooling (FJ-040)
- Container transport with Docker/Podman support (FJ-050)
- Rolling deployment with wave-based execution (FJ-060)
- Drift detection with anomaly scoring (FJ-070)
- Fleet status reporting with 200+ analytics flags (FJ-080)
- Lock file security auditing (FJ-090)
- Configuration validation with 30+ checks (FJ-100)
- Graph analysis: dependency visualization, impact, topology (FJ-110)

### Changed
- Upgraded to BLAKE3 1.8 for 15% faster hashing
- Switched to serde_yaml_ng for improved YAML parsing

## [0.1.0] - 2026-02-16

### Added
- YAML configuration parser with validation (FJ-001)
- Dependency resolver with Kahn's topological sort (FJ-003)
- Execution planner with BLAKE3 desired-state hashing (FJ-004)
- Script codegen for package, file, service, mount resources (FJ-005)
- File resource: create, directory, symlink, absent states (FJ-007)
- Package resource: apt, cargo, uv providers (FJ-006)
- Service resource: systemd start/stop/enable (FJ-009)
- Mount resource: NFS/bind mount/unmount (FJ-006)
- Local transport executor (FJ-010)
- SSH transport executor (FJ-011)
- Full apply orchestration with Jidoka failure policy (FJ-012)
- Atomic lock file persistence (FJ-013)
- BLAKE3 hashing for files, directories, strings (FJ-014)
- Append-only JSONL event log (FJ-015)
- Drift detection via hash comparison (FJ-016)
- CLI subcommands: init, validate, plan, apply, drift, status (FJ-017)
- Recipe system with typed inputs, validation, namespaced expansion (FJ-019)
- Provable contracts integration with 15 falsification tests (FJ-020)
- 254 unit tests across all modules
- Criterion benchmarks with 95% confidence intervals
