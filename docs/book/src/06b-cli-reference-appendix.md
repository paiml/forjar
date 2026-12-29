# CLI Reference Appendix

This appendix documents subcommands not yet covered in the main
[CLI Reference](06-cli.md). Each entry is a minimal stub: purpose and usage.
A CI parity test (`tests/doc_cli_parity.rs`) ensures every subcommand in the
`Commands` enum appears somewhere in this book, so new commands must be added
here (or in a full chapter) before they can merge.

## Build Semantics

### forjar make

Build the named goals and their transitive `depends_on` prerequisites, and
nothing else — what `make <goal>` means.

```bash
forjar make [GOALS...] [-f forjar.yaml] [-n] [-B] [-j <N>] [-p KEY=VALUE] [--yes]
```

The goal closure is downward-closed, so a targeted build can never run against
an unconverged prerequisite (#468). `apply -r`, `-g` and `--subset` resolve the
same way now: each selects its own `depends_on` closure, not an exact match, so
they too can never run against an unconverged prerequisite they did not name.
`--exclude`/`--skip` remain the one place a resource can be cut out from under
a dependent — but the dependent's edge to it is contracted rather than left
dangling, so the dependent still runs with the excluded resource assumed
satisfied, and never sees a reference to a resource no longer in the config
(#466).

With no goals it is equivalent to `forjar apply`. An unknown goal is an error
listing the known targets, never a silent no-op.

Flags mirror make: `-n` dry run, `-B` always-make, `-j` parallel jobs.

Targets marked `phony: true` name an ACTION rather than a file. They are
excluded from bulk `apply`/`plan` and run unconditionally when named as a goal,
which is what keeps a repeated `forjar apply` idempotent.

### forjar find

```bash
forjar find kind:file notes 2026 --root /srv --json
```

Scans one filesystem, live, and prints the kind and path of each entry that matches every
term. `kind:` takes file, dir, symlink or store, and `name:` or a bare word matches part of
the file name in any letter case. Terms are split at white space, also inside quotes. An
empty or unknown term is refused. `--json` prints one object per line with `path`,
`path_lossy` (true when the path is not valid UTF-8), `kind`, `mtime` and `uid`. A store is a
build or package folder such as `target`; it is reported once and its contents are not listed.
On Linux, a mount that shows only part of a filesystem (a bind mount, or a btrfs subvolume)
is skipped unless `--root` names it or a folder below it. Entries that look secret by name
are left out, also when a mount shows them under another name. Folders this user cannot
read are skipped without a message, so run it as a user who can read the tree.

`--db FILE` answers from the list that `forjar find-index` wrote, without a scan. The terms,
the rows and their order are those of the live search on the tree as it was at the build. The
first line tells the age of the list: `# from a list 42 s old`, or with `--json` an object of
its own type, `{"type":"list","list_age_secs":42}`; the rows after it have no `type` field. For an
incomplete list the line ends `, incomplete: 3 paths could not be read`, and the object also
holds `"incomplete":true` and `"not_read":3`. A row is a
candidate from the list, not a fact about the disk: the path may be gone or changed, so look
again before you act on it. `--root` must be the root the list was built for.
`--max-age AGE` (`90s`, `30m`, `12h`, `2d`) refuses an older list. The list is tied to its root
folder by device number, file system id, folder number and birth time, so another disk or folder
at the same path is refused when one of these differs. FAT and squashfs have no id and no birth
time of their own, and a musl build reads no birth time: there another disk under the same
device number may not be told apart. A byte copy of a disk never is. A list that is too old, of
another root, dated after the clock, or written by another layout version ends with exit 5 and
prints nothing. A file that is missing, cannot be read or is not a list ends with exit 1, and so
does a damaged list: one that lost rows, was cut short or has a file of another program beside it
(`FILE-wal`, `FILE-journal`) prints nothing, other damage may show after some rows.
Today's secret and mount rules also hold for the saved rows: what lies below a mount made since
then, or below a folder that became secret since then, is left out, as in a live search.

### forjar find-index

```bash
forjar find-index --root /srv --db /var/lib/forjar/srv.db
```

Scans one filesystem by the same rules as `forjar find` and saves every entry the scan could
read to a SQLite file: one `entry` row per path (path, kind, disk and file size, mtime, uid,
link count, device, inode), one `lost` row per path it could not read, and one `snapshot` row
with the root, a mark of its folder and file system, the start time and both numbers. A store
(such as `target`) has one row, with the size of the folder entry itself, not of its contents;
the files inside it have no rows. A folder that went away while the scan ran is looked at once
more at the end, and each folder that changed since it was read is read again, so that a folder
moved during the scan is found under its new name. A single file moved from a folder still to be
read into one already read can be missing without a word: the list is no snapshot.
`find-index` refuses to start when a file of another program (`-wal`, `-journal`, `-shm`) is
beside `FILE` or `FILE.new`, or when `FILE.new` is itself a finished list. A list with paths that could not be read is incomplete: `find-index` says how
many and names the first 20, and `forjar find --db` says how many in its first line. Three
rules decide whether the new list takes the place of the old one:

- a folder this user may not read, or a path longer than the system allows, is named in the
  list, which is put in place;
- a folder still gone at the end (renamed or removed) keeps the old list, when that one has
  entries; a first list is written and names it;
- any other read error, such as a disk that fails, ends the build and keeps the old list.

A file renamed while the scan runs, or a folder renamed while its parent is being read, can be
missing without a count. Do not delete anything by the list alone: look at the disk again
first.

The new list is built in `FILE.new` and renamed into place when it is complete: a reader sees
the old list or the new one, and a failed or killed build leaves the old one as it was. Only the
user who ran the build can read the file (mode 0600). `FILE.lock` stops a second build of the
same file and stays after the build; an empty `FILE.new` is taken as a leftover and replaced.
The command refuses, and creates nothing, when `FILE` or `FILE.new` is not a list or cannot be
read, when the folder of `FILE` is in a git work tree, when a link in that folder path leads to
another file system, and when the root is a secret path. A scan that finds nothing does not
replace a list that has entries, because an unmounted disk leaves an empty folder; a mount
folder that holds files of its own is not noticed, so check that the disk is mounted before a
scheduled build. The caller chooses where the list goes: nothing refuses the `/` file system.
Give a folder that nobody else can write. `forjar find --db FILE` answers from the list.

### forjar import-makefile

Import a single-makefile, non-recursive build into a forjar config.

```bash
forjar import-makefile [MAKEFILE] [-o <OUTPUT>] [-m <MACHINE>]
```

Runs `make -p --trace -n -B` and joins the two streams it produces: the parsed
database (structure, with unexpanded recipes) and the trace (expanded commands).
Emits one `type: task` resource per target, with `output_artifacts` for file
targets, `phony: true` for `.PHONY` members, `task_inputs` for source
prerequisites, and `depends_on` for prerequisites that are themselves targets —
including order-only (`| dir`) prerequisites, which become edges and never
inputs.

Each logical recipe line is emitted inside its own subshell, reproducing make's
per-line shell isolation, so a `cd` on one line does not affect the next.

**It refuses rather than mistranslates.** Recursive make, `.ONESHELL`,
double-colon rules, VPATH, and GNU make older than 4.0 (which macOS still ships)
are detected and reported, and nothing is written. Review the generated config
before applying it: recipes are make's own expansion, and forjar injects
`set -euo pipefail` where make sets no shell options.

### forjar lsp

Run the forjar.yaml language server on stdio, for editor integration.

```bash
forjar lsp
```

Speaks LSP over stdin/stdout with `Content-Length` framing: diagnostics from the
same validator `forjar validate` uses, plus completion for resource types and
fields. Point your editor's LSP client at this command for `forjar.yaml` files.

## The Unified Verb Surface

### forjar verb

Every capability forjar exposes on **more than one** transport, in one place.

```bash
forjar verb list                 # the surface, one name per line
forjar verb list --json          # with descriptions, read_only, timeouts
forjar verb schema plan          # a verb's input and output JSON Schema
forjar verb call validate --json '{"path":"forjar.yaml"}'
forjar verb serve --port 8737    # the same surface over HTTP
```

The twelve verbs — `validate`, `plan`, `drift`, `lint`, `graph`, `show`,
`status`, `trace`, `anomaly`, `remediate`, `audit`, `workspace` — are
declared **once**, in `src/verb/registry.rs`, and the CLI, MCP and HTTP
transports each render that one declaration. Adding a verb is one row. There is
no second list to keep in step, which is the defect this replaced: the same nine
tools were previously written out four times in `src/mcp/registry.rs`, and only
one of those four copies was reachable in production. Run `forjar verb list` for
the set this binary actually ships; a list typed into a document is the drift
the registry exists to prevent.

`policy-coverage` was on this list and was **withdrawn**. The unified
calculation derived a rule's identity from its `message:` when the rule declared
no `id:`, so two such rules sharing a message collapsed into one and a rule that
never ran was reported as having run — in the one report whose job is to say what
is *not* covered. That defect ([paiml/forjar#369][fj369]) is **fixed**: rule
identity is now `RULE-<index>-<slug>`, and every rule is accounted for as fired
or idle. The leaf is still in `Pending` because re-publishing a tool on every
transport is a decision with its own test surface, not a side effect of a
bugfix — `forjar policy-coverage` remains the way to ask.

[fj369]: https://github.com/paiml/forjar/issues/369

A verb's MCP name is its own name with `forjar_` prefixed and any hyphen folded
to an underscore — `policy-coverage` would publish as `forjar_policy_coverage`.
Both spellings are derived from the one row; no verb on the surface today
carries a hyphen.

All twelve are **read-only**, and that is a property of the surface rather than
a coincidence of which verbs it happens to hold:
`tests/falsification_verb_readonly_surface.rs` fails if any row declares
`Effects::Mutating`. It is published, not assumed — `verb list --json` reports
`read_only` per verb and MCP publishes the same value as `readOnlyHint`, both
derived from one field so they cannot disagree. An agent may call any forjar
verb unattended without risking a change to a machine.

`workspace` is the one verb that unifies part of a subcommand group: `workspace
list` and `workspace current` read, so they are on the surface; `workspace new`,
`select` and `delete` write, so they are not.

It REPORTS a selection; it does not impose one — but since
[paiml/forjar#367][fj367] the other verbs honour the same selection anyway. A
state-reading verb called with `path` and no `state_dir` now resolves
`<config dir>/state/<active>`, the directory `forjar plan --workspace` reaches,
instead of the bare `<config dir>/state` it used to read. Until that fix the two
surfaces answered differently about one project: `forjar plan` reported a
converged resource as unchanged while the `plan` verb reported it as a CREATE,
and `audit` reported zero events over a four-event trail — neither answer
distinguishable from an empty project.

An explicit `state_dir` is still honoured verbatim and never joined onto, so
`workspace_state_dir` remains the path to hand back when a caller wants to PIN a
read: to a workspace that is not the selected one, or against a selection that
might change underneath it.

[fj367]: https://github.com/paiml/forjar/issues/367

Read-only means it does not run what the **config** declares, either. That was
not true before 1.21.1 (forjar#372): planning executed the config's own
`ambient_inputs` commands, shelled out to `sops`/`op` for
`secrets.provider`, and ran `output_equivalence` normalisers — so pointing an
agent at an untrusted repository executed whatever that repository declared, on
a tool advertising `readOnlyHint: true`. The verb surface now plans over a
config with those three keys stripped and reports what it skipped:

```json
{
  "to_create": 1, "lock_relative": true,
  "unattended_skipped": [
    "build: 1 ambient_inputs command(s) not executed; staleness from ambient state not checked",
    "secrets: provider 'sops' not invoked; `{{secrets.*}}` left unresolved"
  ],
  "disclosure": "this surface never executes what a config declares, so 2 …"
}
```

`unattended_skipped` is always present, empty when there was nothing to skip —
that is the case where the unattended plan and `forjar plan` compute the same
thing. **The CLI is unchanged**: `forjar plan` still probes ambient inputs and
still resolves `sops` secrets, because the operator who typed it chose that
config. The distinction is the caller, not the feature.

**This is not all 193 subcommands, and it does not claim to be.** Every CLI leaf
is accounted for in `src/verb/partition.rs` as exactly one of `Unified`,
`CliOnly` (with a written reason) or `Pending` (with an issue). The partition is
total and enforced: a new subcommand that names no bucket fails the build.

#### forjar verb serve

Serves the same verbs over HTTP:

| route | |
|---|---|
| `GET /healthz` | liveness |
| `GET /v1/verbs` | the surface, identical to `verb list --json` |
| `GET /v1/verbs/{name}/schema` | that verb's schemas |
| `POST /v1/verbs/{name}` | invoke, JSON body as params |

```bash
forjar verb serve --port 8737 &
curl -s localhost:8737/v1/verbs
curl -s -X POST -d '{"path":"forjar.yaml"}' localhost:8737/v1/verbs/validate
```

A verb returns **byte-identical** output over HTTP and the CLI; both render
through one function, and a test invokes the same verb over both surfaces and
compares the bytes.

It binds `127.0.0.1` and has **no authentication**, so `--bind` on a routable
address is a deliberate choice and prints a warning. Because every verb is
read-only, exposure leaks configuration rather than granting control — a real
distinction, and not a reason to relax it.

`forjar rules serve` is a different thing entirely: an HMAC-authenticated
*inbound webhook receiver*. It accepts events; it does not expose forjar's
capability set, so it is not part of this surface.

## Config Analysis & Composition

### forjar stack-diff

Unified stack diff — compare two configs (resources, machines, params).

```bash
forjar stack-diff <FILE1> <FILE2> [--json]
```

### forjar config-merge

Merge two forjar config files into one.

```bash
forjar config-merge <FILE_A> <FILE_B> [-o <OUTPUT>] [--allow-collisions]
```

### forjar extract

Extract resources matching tag, group, or glob into a sub-config.

```bash
forjar extract -f forjar.yaml [--tags <TAG>] [--group <GROUP>] [--glob "web-*"] [-o <OUTPUT>]
```

### forjar query

Infrastructure query — search resources across config and state.

```bash
forjar query -f forjar.yaml [--pattern <P>] [--type <T>] [--machine <M>] [--tag <T>] [--live] [--json]
```

`--type` and the `resource_type` field of `--json` use the spelling the config
itself declares — `package`, `github_release` — not the Rust type name. Before
[paiml/forjar#366][fj366-q] the report said `"resource_type": "GithubRelease"`
and `--type github_release` matched nothing, so the value printed could not be
fed back into the filter that produced it. Anything parsing this output for a
capitalised type name needs updating; `--type` is still a case-insensitive
substring match, so `--type github` is unaffected.

[fj366-q]: https://github.com/paiml/forjar/issues/366

### forjar preservation

Preservation checking — verify resources that must never be destroyed.

```bash
forjar preservation -f forjar.yaml [--json]
```

## State & Lock Integrity

### forjar reseal

Regenerate BLAKE3 integrity sidecars from current lock contents (use when a
lock file and its `.b3` sidecar diverge).

```bash
forjar reseal [--file <LOCK> | --all | --machine <NAME>] [--dry-run]
```

### forjar generation

Manage state generations (Nix-style numbered snapshots): list, garbage-collect,
and diff.

```bash
forjar generation <list|gc|diff> [OPTIONS]
```

### forjar state-backend

Remote state backend operations — inspect backend keys.

```bash
forjar state-backend [--state-dir state] [--prefix <PREFIX>] [--json]
```

## Policy & Supply Chain

### forjar policy-coverage

Policy rule coverage analysis. Two questions, one report:

- **which resources any rule is SCOPED to** — `coverage_percent`, `uncovered`
- **what the rules then SAID** — `rules_triggered`, `untriggered_rules`,
  `clean_resources`

The distinction is the point. A resource no rule scopes to is *clean* because
nothing ever looked at it, and a report that printed only "N clean" would call
such a config compliant. `uncovered` is the list of resources that answer holds
vacuously for.

```bash
forjar policy-coverage -f forjar.yaml [--json]
```

`--json` prints `core::policy_coverage::compute_coverage` verbatim — the value,
not a projection of it, so a renderer cannot reshape the answer. There is one
calculation behind this command and no second one anywhere.

A rule that declares no `id:` is named `RULE-<index>-<slug of its message>` in
`untriggered_rules`, where `index` is its position in `policies:`. The index is
part of the name because a slug of the message is not unique: two un-id'd rules
sharing a message used to collapse into one, and the satisfied one disappeared
from `untriggered_rules` instead of being listed. See
[paiml/forjar#369][fj369-pc]. `forjar remediate --policy-id` accepts the same
spelling, so an id printed here is one you can act on.

This command is **CLI-only**. A `policy-coverage` verb shipped briefly on the
unified surface and was withdrawn over that defect. The defect is fixed;
re-shipping the verb publishes a new tool on every transport and is tracked as
its own change.

[fj369-pc]: https://github.com/paiml/forjar/issues/369

### forjar policy-install

Install a compliance pack (e.g., `cis-ubuntu-22`, `nist-800-53`, `soc2`, `hipaa`).

```bash
forjar policy-install <PACK> [--output-dir policies] [--json]
```

### forjar digest

Record a recipe's BLAKE3 digest in a `<recipe>.digest.json` sidecar, or
re-check the recipe against one already recorded. `--verify` exits non-zero
when the hashes differ.

```bash
forjar digest <RECIPE> [--verify] [--json]
```

**This is tamper evidence, not a signature.** There is no key, so anyone who
can edit the recipe can recompute the sidecar next to it. It catches accidental
edits and transfer corruption; it does not authenticate an author and must not
gate an apply against an attacker with write access.

Until v1.24 this verb was `forjar sign`, and it wrote `signature` and `signer`
fields that `--verify` never read — a sidecar edited to
`"signature": "deadbeef", "signer": "root@prod"` still reported
`"valid": true`. The fields are gone rather than fixed; `forjar sign --pq`,
which made the same claim twice, is gone with them. See
[paiml/forjar#405][fj405].

For a keyed check over state locks, use `forjar lock-sign --key K` and
`forjar lock-verify-sig --key K`, which recompute `blake3(lock ++ key)` and
compare it.

[fj405]: https://github.com/paiml/forjar/issues/405

### forjar remediate

Compute the corrections your config's own `policies:` block determines, and
print the corrected document.

```bash
forjar remediate -f forjar.yaml [--policy-id SEC-MODE]... [--json]
```

**It never writes.** The corrected document goes to stdout and the summary to
stderr, so `forjar remediate > forjar.new.yaml` is the write and you perform it
after reading the diff. That diff is short: the correction replaces the byte
range of one scalar, and every other byte — comments, quote style, key order,
blank lines — is copied through unchanged.

**The value comes from your policy, never from forjar.** Only `assert` rules
determine a fix, because only an `assert` names the value a field must have:

| rule type | says | fix |
|-----------|------|-----|
| `assert`  | field must EQUAL X | write X |
| `deny` / `warn` | field must NOT equal X | none — X is what to avoid |
| `require` | field must be set | none — no value is named |
| `limit`   | a list must stay in bounds | none — no scalar to set |

Everything else is reported in `remaining_violations` with the reason, which is
usually the more useful half of the output. Forjar also refuses, rather than
guesses, when the value it would edit is written in flow style, is a block
scalar, is an anchor or alias, appears twice, or does not match the value the
parser resolved — the last of which means it came from an `includes:` file, a
recipe or a `{{template}}`, so editing the literal would not change anything.

Remediation reads inline `policies:` only. A project whose rules come from a
compliance pack gets a `scope_note` saying so rather than a silent zero.

## Multi-Stack Orchestration

### forjar multi-apply

Multi-config apply ordering — analyze cross-stack dependencies and report the
correct apply order.

```bash
forjar multi-apply -f <CONFIG> -f <CONFIG2> [--json]
```

### forjar stack-graph

Stack dependency graph across multiple config files.

```bash
forjar stack-graph -f <CONFIG> -f <CONFIG2> [--json]
```

### forjar parallel-apply

Parallel multi-stack apply with a bounded worker pool.

```bash
forjar parallel-apply -f <CONFIG> -f <CONFIG2> [--max-parallel 4] [--json]
```

## Agents & Registries

### forjar agent

Pull agent / hybrid push-pull enforcement — one-shot push by default, daemon
loop with `--pull`.

```bash
forjar agent -f forjar.yaml [--pull] [--interval 60] [--auto-apply] [--json]
```

### forjar agent-registry

Agent recipe registry — list agent recipes by category.

```bash
forjar agent-registry [--registry-dir <DIR>] [--category <CAT>] [--json]
```

### forjar catalog-list

Service catalog listing — browse the service catalog by category.

```bash
forjar catalog-list [--catalog-dir <DIR>] [--category <CAT>] [--json]
```

## Environments

### forjar environments

Manage named environments (dev, staging, prod): list, diff, rollback, and
history.

```bash
forjar environments <list|diff|rollback|history> [OPTIONS]
```

## Plugins

### forjar plugin

Manage WASM resource plugins: list, verify, init, install, build, run, remove.

```bash
forjar plugin <list|verify|init|install|build|run|remove> [OPTIONS]
```

## Provisioning & Distribution

### forjar iso-export

ISO distribution export — export config and state for offline installation.

```bash
forjar iso-export -o <OUTPUT_DIR> -f forjar.yaml [--include-binary] [--json]
```

### forjar import-brownfield

Brownfield state import — scan an existing machine and import discovered
resources into state.

```bash
forjar import-brownfield [-m localhost] [-s package -s file -s service] [-o <OUTPUT>] [--json]
```

### forjar dist

Generate distribution artifacts (installer script, Homebrew formula,
cargo-binstall metadata, Nix flake, GitHub Action, deb/rpm specs).

```bash
forjar dist [--installer|--homebrew|--binstall|--nix|--github-action|--deb|--rpm|--all] [-o <OUT>] [--json]
```

**Checksum resolution.** Artifacts that embed real SHA-256 checksums
(`--homebrew`, `--nix`) need a release to pin against:

```bash
# Pin a release tag — checksums are fetched from the GitHub release
forjar dist --homebrew --version v1.6.1

# Or resolve checksums offline from a local SHA256SUMS-format file
forjar dist --nix --version v1.6.1 --checksums-file dist/SHA256SUMS
```

**Verification (FJ-3607).** Validate the generated installer before you ship it:

```bash
# Tier 1 (static): generate to a temp dir and check the installer with
# `sh -n`, bashrs lint, required-snippet presence, and download-URL structure
forjar dist --installer --verify

# Tier 2 (runtime): actually RUN the installer inside ubuntu (gnu) and
# alpine (musl) containers against a locally-staged tarball, asserting the
# binary lands in install_dir and version_cmd succeeds. Requires
# Docker/Podman and implies --verify; cleanly skips when no runtime is found.
forjar dist --installer --verify-containers
```

## `forjar codegen`

Emit the shell a resource *generates*, resolved exactly as `apply` would resolve
it — templates expanded, secrets substituted.

```bash
forjar codegen -f machines/lambda-labs/forjar.yaml -r media-backup --phase apply
forjar codegen -f forjar.yaml -r root-disk-budget --phase state-query
```

`--phase` is `apply` (default), `check`, `state-query`, or `reaper`.

Most resource types describe state directly; a few — `disk_budget`, `backup_sync`
— have a *synthesised shell script* as their real payload. That artifact cannot
be reviewed, debugged, or dogfooded unless you can get at it, and reading the
handler's source is not the same thing as reading what it emits for your config.

To preview a `disk_budget` reclaim, emit the **reaper** rather than the apply
script:

```bash
forjar codegen -f forjar.yaml -r root-disk-budget --phase reaper > /tmp/reaper.sh
sh /tmp/reaper.sh    # lists what it WOULD reclaim; deletes nothing
```

The reaper deletes only when `FORJAR_BUDGET_EXECUTE=1` is set, which is granted
in exactly two places: the generated systemd unit, and the pass `forjar apply`
runs. Run by hand it inspects, and says `mode=dry-run` on its start and
completion lines.

`--phase apply` emits the **installer**, not a preview: it writes the reaper and
its units, grants the reclaim opt-in, and (for `sudo: true`) re-elevates through
`sudo bash`. The recipe once documented here — `--phase apply` piped to `sh`
with `FORJAR_BUDGET_DRY_RUN=1` — reclaimed 1.5 TB, because that variable is read
by the reaper on the target and survives neither `sudo` (`env_reset`) nor `ssh`
(no `SendEnv`). For the same reason, `forjar apply` now refuses to run at all
when `FORJAR_BUDGET_DRY_RUN` is set and the scope holds a `disk_budget`: it
cannot honour the request and will not pretend to. To preview an apply, use
`forjar apply --dry-run` (forjar#334).

## `forjar verify`

Regenerate a resource's declared outputs into a **scratch tree** and report
whether they still reproduce.

```bash
forjar verify                      # every resource in forjar.yaml
forjar verify -r apr-build         # one resource
forjar verify --tag stack-tools    # a tagged subset
forjar verify --json               # machine-readable, for CI gating
forjar verify --keep-scratch       # leave the scratch tree to inspect a mismatch
forjar verify --check-declared-inputs   # fail on a read outside task_inputs
```

`--check-declared-inputs` (GH-244) runs the resource twice: once from a full
copy of `working_dir`, once from a tree containing only the glob-expanded
`task_inputs`. If the full run reproduces and the declared-only run does not,
the resource read something it never declared and the verdict is
`UndeclaredInput`. The early return matters: a non-deterministic generator
fails BOTH runs and stays `Diverged`, because blaming the declaration for a
generator's own instability is the misdiagnosis this replaces.

It sees reads of files inside the project tree. It cannot see a read of
`/usr/share/fonts` or a tool version, because those exist in the scratch tree
too — declare those with `ambient_inputs` instead.

Exits non-zero if any resource diverged or failed to regenerate, so it gates
cleanly in CI.

The defining property is a **negative** one: `verify` never writes a declared
output path. That is why there is no `--fix`, `--restore` or `--write` flag —
a flag that relaxed the guarantee would make it conditional on every caller
remembering not to pass it, which is not a guarantee at all. The restriction is
enforced structurally in `core::verify` rather than by convention.

Use it to answer "would this still build the same thing?" without disturbing the
artifact you are asking about — the question `apply` cannot answer, because
answering it is the same act as changing it.

## `forjar dogfood`

Exercise forjar's generated artifacts against **real external tools and real
on-disk shapes**, and fail when reality disagrees with what the code assumes.

```bash
forjar dogfood          # human-readable
forjar dogfood --json   # machine-readable, for release receipts
```

This is not a second test suite. Unit tests are written by the same person as
the code, so a fixture can only ever confirm the assumption it was built from —
which is how three releases in two days each shipped a bug that 12,904 passing
tests, a five-gate clean room and a 19-check CI run all missed:

- `backup_sync` read rclone's `--combined` status characters inverted, so files
  that were **not** backed up left the coverage denominator and a backup missing
  data reported *higher* coverage than one with everything. The test stub emitted
  whichever characters the author believed in.
- `disk_budget` required both `CACHEDIR.TAG` and `.rustc_info.json` on a cargo
  target dir. Across a real 4.6 TB tree, **zero of sixteen** marker-bearing
  directories had the pair. The fixture had both because the author believed both
  were present.

So each exercise invokes the actual tool (`rclone check --combined`, not a stub
of it), builds the layouts that really occur on disk, and executes emitted shell
under `bash` — the interpreter every forjar transport actually uses. **A missing
external tool is a failure, not a skip:** dogfooding a resource built on a tool's
output format, without that tool, proves nothing.

Coverage is declared by an exhaustive match over `ResourceType`, so a new
resource type **fails to compile** until its dogfood status is stated, and
`NotApplicable` requires a written reason that prints on every run:

```
PASS  disk_budget   detection rule correct on all 4 real shapes: repo root,
                    per-arch, registry (excluded), cc source dir (excluded)
PASS  backup_sync   rclone v1.75.0: --combined characters confirmed = * + -

not exercised (16 types):
  package     mutates system packages
  docker      requires a docker daemon
  ...
```

That property is the point. The previous shell-script gate covered only `file`
resources and still reported success while two new resource types shipped
broken — a gate that can quietly stop covering things is worse than none,
because it reports GO with authority.

## Host Operations (#446)

Three verbs for the moment before a converge: what is this machine, can I
run one command on it, and will the declared resources be able to write
where they intend to. All three go through the same transport `apply` uses
and take `-f forjar.yaml` for the machine inventory; none needs a resource.

### forjar exec

```bash
forjar exec <machine> -- <cmd...>
forjar exec web1 -f forjar.yaml -- df -h /var
forjar exec web1 --json -- sh -c 'echo hi; exit 3'
```

Runs the operator's argv on `<machine>`, shell-quoted word by word (a
quote, a space or a `$` reaches the remote command unchanged), forwards
stdout and stderr byte for byte, and exits with the remote exit code.
`--json` prints `{machine, exit_code, stdout, stderr}`. When stderr
contains `Permission denied`, one hint line follows it pointing at
`forjar doctor --machine`.

### forjar facts

```bash
forjar facts <machine>
forjar facts web1 --json
```

One POSIX `sh` script (validated by bashrs like every script forjar runs)
reports the host: hostname, OS, kernel, uptime, the connecting user with
uid and groups, whether `sudo -n` works, the login shell, the PATH the
transport sees, IPv4 addresses, cpu and memory, every real filesystem with
use and inode use, and whether `bash sh curl wget git python3 systemctl
apt-get dnf yum tar sudo` are on the PATH. A value the host cannot report
is left unset — a uid that does not parse is `?`, never `0`.

### forjar observe

```bash
forjar observe --host host-a
```

Reads this machine once and prints one JSON line per value, with the fields
`host`, `signal`, `entity`, `value_num`, `value_text`, `unit`, `ts`, `src` and
`status`. The signals are `host.load1`, `host.load5`, `host.tasks`,
`host.mem_avail`, `host.mem_total`, `host.swap_used`, `host.uptime`,
`host.boot_id` and `host.cpus`. A value that cannot be read is printed with
status `not_measured`, null values and the reason on stderr; it is never 0.
Off Linux the `/proc` signals are `not_applicable`.

### forjar surface

```bash
forjar surface
forjar surface --format json
```

Lists every command of this binary, nested ones too, with its intent, the
transports it can be reached on (`cli`, `mcp`, `http`) and its status: `unified` is on all three,
`cli-only` gives the reason why it is not, and `pending` names the ticket. A
test compares the list with the commands the binary accepts, in both directions.

| Intent | The strongest thing the command can do, whatever flags it gets |
|---|---|
| `read` | prints what it finds, or a verdict |
| `write` | writes config, state, store or build files on this computer |
| `act` | changes a machine or a remote service, or runs commands from the config |
| `serve` | runs until it is stopped, or answers another program |

A file that you name with a flag, such as `--output`, does not count.

A nested command names its noun: `gate` in `forjar gate comply`. Every other
command acts on the noun `host`, which you may write or leave out: `forjar host
apply` is `forjar apply`.

### forjar comply

Judges a config by every rule of `validate --check-*` in one pass and reports
all findings. `forjar host comply` is the same command.

```bash
forjar comply -f forjar.yaml
forjar comply -f forjar.yaml --rule secrets --rule resource-count=20
forjar comply -f forjar.yaml --format json
```

| Exit | Verdict |
|---|---|
| 0 | `pass`: every rule was judged and nothing was found |
| 1 | `fail`: at least one rule found something |
| 2 | `no_verdict`: the config is not valid, or a rule could not be judged |
| 3 | `contract_broken`: a rule printed no JSON or was killed |

`forjar validate --check-<rule>` prints its findings and mostly exits 0 even
when there are some, so a script should ask `comply`. Those flags stay as they
are until 2027-01-31.

Some rules are not judged unless you name them, and the output lists them: the
ones that need a value (`--rule NAME=VALUE`). Flags that print scores without a
line between good and bad, and `--check-connectivity`, which connects to the
machines, are never judged.

### forjar disk comply

Judges the disk of the computer it runs on. It changes nothing.

```bash
forjar disk comply -f forjar.yaml
forjar disk comply -f forjar.yaml -m build-host --format json
```

| Rule | Passes when |
|---|---|
| `free-space` | the filesystem of each `disk_budget` has at least `budget_critical_free_gb` free (default 50) |
| `tmpdir` | `TMPDIR` is set and is a directory |
| `scratch-cleanup` | `/tmp`, `/var/tmp` and `TMPDIR` each lie under a root of a `ttl_tree` reclaim rule |

The exit codes are those of `forjar comply`. Without a `disk_budget` there is no
floor, so `free-space` has no verdict. When several machines have a budget, say
with `-m` which one this computer is.

### forjar image comply

Judges every version the config pins for this computer by running the program
with `--version`. It changes nothing.

```bash
forjar image comply -f forjar.yaml
forjar image comply -f forjar.yaml -m build-host --format json
```

It asks for each `github_release` with a version tag and each `package` with
`provider: cargo` and a `version`. A pin of another provider has no verdict
(exit 2), because its version is only read from a package database. The exit
codes are those of `forjar comply`. `forjar image` without a subcommand makes an
image, as before.

### forjar permission-deny

```bash
forjar permission-deny --log refusals.jsonl --label build-1 < event.json
```

Refuses a Claude Code `PermissionRequest` event for the `Bash` tool, for
sessions where nobody is there to answer. It reads the event on stdin and prints
a fixed refusal that asks for one plain command with full paths. It has no way
to approve a request. An event for another tool or another hook event gets no
output; an event that cannot be read, or is larger than 4 MiB, is refused. The
exit code is 0, or 1 when stdout cannot be written.

`--log` appends one JSON line per refusal, with the fields `ts`, `session`,
`agent` and `command`, to a file with mode 0600. An argument can hold a secret,
so `command` is only the first word of the command, followed by ` ***` when
there is more: `curl -u me:pw https://a.b` is logged as `curl ***`. A first word
is logged only if it is made of ASCII letters, digits, `_`, `.`, `/` and `-` and
does not start with a dash; any other, such as `TOKEN=abc`, is logged as `***`.
`session` is `--label`, or else the session id, and every field is cut at 80
characters. The full command is in the session's own transcript: find it there by
time, session and agent. The log is written after the refusal, and a log that
cannot be written is only reported on stderr.

If the binary is missing, crashes or hangs, this entry does not answer and the
question stays open. A second entry that prints the same refusal without forjar
covers that:

```json
{"hooks": {"PermissionRequest": [{"matcher": "Bash", "hooks": [
  {"type": "command", "timeout": 5, "command": "/usr/local/bin/forjar permission-deny --log ~/refusals.jsonl"},
  {"type": "command", "timeout": 5, "command": "echo '{\"hookSpecificOutput\":{\"hookEventName\":\"PermissionRequest\",\"decision\":{\"behavior\":\"deny\",\"message\":\"refused, nobody is here to answer; write one plain command with full paths\"}}}'"}
]}]}}
```

### forjar doctor --machine

```bash
forjar doctor --machine web1 -f forjar.yaml
forjar doctor --machine web1 -f forjar.yaml --json
```

The local `forjar doctor` checks the controller; `--machine` diagnoses the
target, read-only: reachability, the facts above, PATH sanity (a warning
when `/usr/local/bin` or `/usr/sbin` is missing — the recurring cause of
"command not found" over SSH), disk pressure (warn under 10% or 1 GiB
free, fail under 2%), inode pressure (warn under 5% free), every `file`
resource's destination directory (exists, `owner:group`, mode, writable by
the connecting identity, sudo), and the executables the machine's
resources need (the package provider's manager, `systemctl` for services,
`curl`/`wget` for downloads, `git` for git sources). The exit code is
non-zero only when a check fails.

## forjar pool

`forjar pool plan --max-seats N --max-seats-per-labels N --max-launch-per-tick N`
reads a pool snapshot as JSON on stdin and writes one JSON action per line on
stdout. `--max-age-secs` defaults to the 12 hour hard TTL and
`--idle-retire-secs` defaults to 600. Bad input exits with a validation error
and prints nothing.

## forjar merge-queue

```bash
forjar merge-queue reconcile --policy mq.yaml [--ledger shadow.jsonl] [--shadow | --apply]
forjar merge-queue shadow-check --ledger shadow.jsonl [--min-secs 7200]
```

`forjar merge-queue reconcile` computes a deterministic merge-queue reconcile
plan from `QueueInput` JSON on stdin against `--policy`, optionally appending a
`ShadowLedgerEntry` JSONL record to `--ledger`. `--shadow` (default) never
authorizes live mutations; `--apply` emits a live-mode plan without mutating
GitHub directly. `forjar merge-queue shadow-check` verifies that `--ledger`
meets the `--min-secs` soak window (default `7200`) with zero faults.

## forjar gate

```bash
forjar gate verify-proof <bundle> [--token <path>] [--repository owner/name] [--workflow <path>] [--ref refs/heads/...]
forjar gate comply [<gate> | --all] [-f forjar.yaml] [--json]
```

`forjar gate verify-proof` verifies a JSON proof bundle against its optional
`--token` signing claims (`--repository`, `--workflow`, `--ref`).
`forjar gate comply` reports compliance rules (`C1`, `C2`) for a named gate or
`--all` gates in `-f forjar.yaml` (default), optionally as `--json`; exits `0`
on pass, `1` on failure, or `2` when nothing is evaluated or a rule is
unmeasured.
