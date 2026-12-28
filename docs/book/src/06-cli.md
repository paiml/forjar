# CLI Reference

## Global Usage

```
forjar [OPTIONS] <COMMAND>
```

### Global Options

| Flag | Description |
|------|-------------|
| `-v, --verbose` | Increase verbosity (`-v` info, `-vv` debug, `-vvv` trace) |
| `--no-color` | Disable colored output (also honors `NO_COLOR` env) |
| `-h, --help` | Print help |
| `-V, --version` | Print version |

## Commands

### `forjar init`

Initialize a new forjar project.

```bash
forjar init [PATH]
```

| Argument | Default | Description |
|----------|---------|-------------|
| `PATH` | `.` | Directory to initialize |

Creates `forjar.yaml` and `state/` directory.

### `forjar validate`

Validate configuration without connecting to machines.

```bash
forjar validate -f <FILE>
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `--strict` | off | Extended validation (machine refs, paths, deps, templates) |
| `--deep` | off | Run all deep checks (templates, deps, overlaps, secrets, naming) |
| `--exhaustive` | off | Cross-reference and param usage validation |
| `--json` | off | Output as JSON |
| `--deny-unknown-fields` | off | Reject configs with unknown YAML fields |

**Default checks** (always run):
- YAML parse validity, unknown field warnings (FJ-2500)
- Version is "1.0", name is non-empty
- Resources reference valid machines and dependencies
- No circular dependencies
- Type-specific required fields and valid states
- Format validation: mode, port, path, owner/group, addr (FJ-2501)

**Deep checks** (`--deep`):
- Template variable resolution (`--check-templates`)
- Circular dependency detection (`--check-circular-deps`)
- Resource overlap detection (`--check-overlaps`)
- Hardcoded secret scan (`--check-secrets`)
- Naming convention enforcement (`--check-naming`)
- Drift coverage verification (`--check-drift-coverage`)
- Idempotency verification (`--check-idempotency`)
- Exhaustive cross-reference validation

**Extended validation checks:**

```bash
# Check resource count per machine (warn if over threshold)
forjar validate -f forjar.yaml --check-resource-count 50

# Detect duplicate file paths across resources
forjar validate -f forjar.yaml --check-duplicate-paths

# JSON output for CI integration
forjar validate -f forjar.yaml --check-duplicate-paths --json

# Detect circular dependency chains
forjar validate -f forjar.yaml --check-circular-deps

# Verify all machine references in resources exist
forjar validate -f forjar.yaml --check-machine-refs

# Check provider consistency per machine
forjar validate -f forjar.yaml --check-provider-consistency

# Verify state field values for each resource type
forjar validate -f forjar.yaml --check-state-values

# Detect machines defined but not referenced by any resource
forjar validate -f forjar.yaml --check-unused-machines

# Verify resource tags follow kebab-case naming conventions
forjar validate -f forjar.yaml --check-tag-consistency

# Verify all depends_on targets reference existing resources
forjar validate -f forjar.yaml --check-dependency-exists

# Detect resources targeting the same file path on the same machine
forjar validate -f forjar.yaml --check-path-conflicts-strict

# Detect duplicate resource base names across groups
forjar validate -f forjar.yaml --check-duplicate-names

# Verify resource groups are non-empty
forjar validate -f forjar.yaml --check-resource-groups
```

### `forjar plan`

Show execution plan (what would change).

```bash
forjar plan -f <FILE> [-m MACHINE] [-r RESOURCE] [-t TAG] [--state-dir DIR] [--json] [--output-dir DIR] [--env-file PATH]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `-m, --machine` | all | Filter to specific machine |
| `-r, --resource` | all | Filter to specific resource |
| `-t, --tag` | all | Filter to resources with this tag |
| `--state-dir` | `state` | Directory for lock files |
| `--json` | false | Output plan as JSON |
| `--output-dir` | — | Write generated scripts to directory for auditing |
| `--env-file` | — | Load param overrides from external YAML file |

Output symbols (text mode):
- `+` Create (new resource)
- `~` Update (state changed)
- `-` Destroy (state=absent)
- ` ` No-op (unchanged)

JSON mode outputs the full `ExecutionPlan` with changes, actions, and summary counts.

The `--output-dir` flag writes all generated scripts (check, apply, state_query) per resource to the specified directory. Useful for auditing, code review, and offline inspection of what forjar would execute.

### `forjar apply`

Converge infrastructure to desired state.

```bash
forjar apply -f <FILE> [-m MACHINE] [-r RESOURCE] [-t TAG] [--force] [--dry-run] [--check] [--no-tripwire] [-p KEY=VALUE] [--auto-commit] [--timeout SECS] [--state-dir DIR] [--json] [--report] [--env-file PATH]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `-m, --machine` | all | Filter to specific machine |
| `-r, --resource` | all | Filter to specific resource |
| `-t, --tag` | all | Filter to resources with this tag |
| `--force` | false | Re-apply all resources (ignore cache) |
| `--dry-run` | false | Show plan without executing |
| `--format FORMAT` | `text` | What to print: `text`, `json` or `events` (one JSON event for each line), and with `--dry-run` also `graph`, `cost` or `check` |
| `--no-tripwire` | false | Skip provenance event logging (faster) |
| `-p, --param` | — | Override parameter: `-p env=production` |
| `--auto-commit` | false | Git commit state after successful apply |
| `--timeout` | — | Timeout per transport operation (seconds) |
| `--state-dir` | `state` | Directory for lock files |
| `--json` | false | Output apply results as JSON |
| `--env-file` | — | Load param overrides from external YAML file |
| `--report` | false | Print per-resource timing report after apply |
| `--check` | false | Run check scripts instead of apply (exit 0=converged, non-zero=needs changes) |
| `--force-unlock` | false | Remove a stale state lock and proceed (use when a previous apply was interrupted) |
| `--operator` | `$USER@hostname` | Operator identity for authorization (checked against `allowed_operators` on machines) |

State locking: When apply starts, forjar creates `state/.forjar.lock` containing the current PID. If another apply is already running against the same state directory, the command exits with an error suggesting `--force-unlock`. Stale locks (PID no longer running, detected via `/proc/<pid>`) are reported but not automatically removed. The lock file is removed on completion.

### `forjar drift`

Detect unauthorized changes (tripwire).

```bash
forjar drift -f <FILE> [-m MACHINE] [--state-dir DIR] [--tripwire] [--alert-cmd CMD] [--dry-run] [--json] [--env-file PATH]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `-m, --machine` | all | Filter to specific machine |
| `--state-dir` | `state` | Directory for lock files |
| `--tripwire` | false | Accepted for compatibility; changes nothing — any drift exits 1 on every run (PMAT-562) |
| `--alert-cmd` | — | Run command on drift detection (sets `$FORJAR_DRIFT_COUNT`) |
| `--auto-remediate` | false | Auto-fix drift: force re-apply all resources to restore desired state |
| `--dry-run` | false | List resources that would be checked without connecting to machines |
| `--json` | false | Output drift report as JSON |
| `--env-file` | — | Load param overrides from external YAML file |

Drift detection covers **all resource types**:
- **File** resources: BLAKE3 hash of file content on disk vs lock
- **Non-file** resources (package, service, mount, user, cron, docker, network): re-runs the resource's `state_query_script` via transport and compares the BLAKE3 hash of the output against the `live_hash` stored at apply time

JSON mode outputs `{ "drift_count": N, "findings": [...] }` with machine, resource, expected/actual hash for each finding.

### `forjar status`

Show current state from lock files.

```bash
forjar status [--state-dir DIR] [-m MACHINE] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--state-dir` | `state` | Directory for lock files |
| `-m, --machine` | all | Filter to specific machine |
| `--json` | false | Output status as JSON |

**Status dashboard flags:**

```bash
# Show convergence percentage per machine
forjar status --state-dir state --convergence-percentage

# Show failed resource count per machine
forjar status --state-dir state --failed-count

# Show drifted resource count per machine
forjar status --state-dir state --drift-count

# JSON output for all dashboard metrics
forjar status --state-dir state --convergence-percentage --json

# Show last apply duration per resource
forjar status --state-dir state --resource-duration

# Show which resources target each machine
forjar status -f forjar.yaml --machine-resource-map

# Fleet-wide convergence summary
forjar status --state-dir state --fleet-convergence

# Show BLAKE3 hashes per resource
forjar status --state-dir state --resource-hash

# Drift percentage per machine
forjar status --state-dir state --machine-drift-summary

# Show total apply count per machine from event log
forjar status --state-dir state --apply-history-count

# Show number of lock files across fleet
forjar status --state-dir state --lock-file-count

# Show resource type breakdown
forjar status -f forjar.yaml --resource-type-distribution

# Show time since last apply per resource
forjar status --state-dir state --resource-apply-age

# Show time since first apply per machine
forjar status --state-dir state --machine-uptime

# Show apply frequency per resource over time
forjar status --state-dir state --resource-churn

# Show timestamp of last drift detection per resource
forjar status --state-dir state --last-drift-time

# Show resource count per machine
forjar status -f forjar.yaml --machine-resource-count

# Weighted convergence score across fleet
forjar status --state-dir state --convergence-score
```

### `forjar history`

Show apply history from event logs.

```bash
forjar history [--state-dir DIR] [-m MACHINE] [-n LIMIT] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--state-dir` | `state` | Directory for lock files |
| `-m, --machine` | all | Filter to specific machine |
| `-n, --limit` | `10` | Show last N apply events |
| `--json` | false | Output as JSON |

Reads `state/{machine}/events.jsonl` and displays apply start/complete events in reverse chronological order.

### `forjar show`

Show the fully resolved config (recipes expanded, templates resolved, secrets injected).

```bash
forjar show -f <FILE> [-r RESOURCE] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `-r, --resource` | all | Show specific resource only |
| `--json` | false | Output as JSON instead of YAML |

Useful for debugging template resolution, recipe expansion, and secrets injection without running apply.

```bash
# Show full resolved config
forjar show -f forjar.yaml

# Show single resource (e.g., from a recipe)
forjar show -f forjar.yaml -r web/site-config

# Pipe to jq for structured queries
forjar show -f forjar.yaml --json | jq '.resources | keys'
```

### `forjar graph`

Show resource dependency graph.

```bash
forjar graph -f <FILE> [--format mermaid|dot]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `--format` | `mermaid` | Output format: `mermaid` or `dot` |

Mermaid output can be pasted into GitHub markdown or rendered with mermaid-cli. DOT output is compatible with Graphviz.

**Graph analysis flags:**

```bash
# Show root resources (no dependencies)
forjar graph -f forjar.yaml --root-resources

# Output as edge list (source → target pairs)
forjar graph -f forjar.yaml --edge-list

# JSON output for both
forjar graph -f forjar.yaml --root-resources --json
forjar graph -f forjar.yaml --edge-list --json

# Show disconnected subgraphs (connected components)
forjar graph -f forjar.yaml --connected-components

# Output graph as adjacency matrix
forjar graph -f forjar.yaml --adjacency-matrix

# Show longest dependency chain
forjar graph -f forjar.yaml --longest-path

# Show in-degree (dependents) per resource
forjar graph -f forjar.yaml --in-degree

# Show out-degree (dependencies) per resource
forjar graph -f forjar.yaml --out-degree

# Show graph density (edges / max-possible-edges)
forjar graph -f forjar.yaml --density

# Output resources in valid topological execution order
forjar graph -f forjar.yaml --topological-sort

# Show resources on the longest dependency chain
forjar graph -f forjar.yaml --critical-path-resources

# Show sink resources (nothing depends on them)
forjar graph -f forjar.yaml --sink-resources

# Check if dependency graph is bipartite
forjar graph -f forjar.yaml --bipartite-check
```

### `forjar destroy`

Remove all managed resources (reverse teardown).

```bash
forjar destroy -f <FILE> [-m MACHINE] [--yes] [--state-dir DIR]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `-m, --machine` | all | Filter to specific machine |
| `--yes` | false | **Required** — confirm destructive operation |
| `--state-dir` | `state` | Directory for lock files |

Resources are removed in reverse topological order (dependents first). On success, state lock files are cleaned up. Requires `--yes` flag as a safety gate.

### `forjar import`

Scan a machine and generate a forjar.yaml from its current state.

```bash
forjar import --addr <HOST> [--user USER] [--name NAME] [--output FILE] [--scan types]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--addr` | — | Machine address (IP, hostname, or `localhost`) |
| `--user` | `root` | SSH user |
| `--name` | derived from addr | Machine name in config |
| `--output` | `forjar.yaml` | Output file path |
| `--scan` | `packages,files,services` | Comma-separated scan types |

Scan types: `packages` (dpkg), `services` (systemctl), `files` (/etc/*.conf), `users` (non-system users), `cron` (root crontab). The generated config should be reviewed and customized before applying.

```bash
# Import from a remote machine
forjar import --addr 10.0.0.1 --name prod-web --output prod-web.yaml

# Import just packages from localhost
forjar import --addr localhost --scan packages -v

# Import users and cron jobs
forjar import --addr localhost --scan users,cron -v
```

### `forjar diff`

Compare two state snapshots to see what changed between applies.

```bash
forjar diff <FROM> <TO> [-m MACHINE] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `FROM` | — | First state directory (older) |
| `TO` | — | Second state directory (newer) |
| `-m, --machine` | all | Filter to specific machine |
| `--json` | false | Output as JSON |

Output symbols (text mode):
- `+` Resource added
- `-` Resource removed
- `~` Resource changed (hash or status differs)

```bash
# Compare before/after state
forjar diff state-before/ state-after/

# JSON output for scripting
forjar diff state-v1/ state-v2/ --json

# Filter to one machine
forjar diff state-v1/ state-v2/ -m web-server
```

Useful for auditing what changed across apply runs, reviewing infrastructure changes, and debugging state drift.

### `forjar check`

Run check scripts against live machines to verify pre-conditions without applying.

```bash
forjar check -f <FILE> [-m MACHINE] [-r RESOURCE] [--tag TAG] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `-m, --machine` | all | Filter to specific machine |
| `-r, --resource` | all | Filter to specific resource |
| `--tag` | all | Filter to resources with this tag |
| `--json` | false | Output as JSON |

```bash
# Check all resources
forjar check -f forjar.yaml -v

# Check a specific resource
forjar check -f forjar.yaml -r nginx-config

# Check only web-tagged resources
forjar check -f forjar.yaml --tag web

# JSON output for CI pipelines
forjar check -f forjar.yaml --json
```

Exits non-zero if any check fails. Useful for pre-flight validation in CI/CD pipelines before running `apply`.

### `forjar doctor`

Pre-flight system diagnostic. Checks that all required tools and infrastructure are available.

```bash
forjar doctor [-f <FILE>] [--json] [--fix] [--network]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | none | Config file (enables SSH/container checks) |
| `--json` | false | JSON output |
| `--fix` | false | Auto-fix issues (e.g., create missing state dir) |
| `--network` | false | Test SSH connectivity to all machines |

Checks performed:
- **bash**: Bash shell available
- **ssh**: SSH client available (when config has SSH machines)
- **container**: Docker/Podman runtime available (when config has containers)
- **age**: age identity file exists (when config has encrypted secrets)
- **state-dir**: State directory exists and is writable
- **git**: Git available
- **sandbox**: Sandbox backends available for `forjar test` (pepita, docker/podman, chroot)

```bash
forjar doctor                         # basic checks
forjar doctor -f forjar.yaml          # include config-aware checks
forjar doctor -f forjar.yaml --fix    # auto-fix what we can
forjar doctor --network               # test SSH to all machines
forjar doctor --json                  # JSON output for tooling
```

### `forjar fmt`

Format (normalize) a forjar.yaml config file.

```bash
forjar fmt -f <FILE> [--check]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `--check` | false | Check formatting without writing (exit non-zero if unformatted) |

```bash
# Format a config file in place
forjar fmt -f forjar.yaml

# Check formatting (useful in CI)
forjar fmt -f forjar.yaml --check
```

Parses the YAML, validates it, and re-serializes in canonical format. Idempotent — running twice produces the same output. Use `--check` in CI to enforce consistent formatting.

### `forjar lint`

Check config for best practice warnings beyond basic validation.

```bash
forjar lint -f <FILE> [--json] [--strict] [--sarif] [--policy-dir <DIR>] [--max-cyclomatic <N>]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `--json` | false | Output as JSON |
| `--strict` | false | Enable built-in policy rules (FJ-221) |
| `--sarif` | false | Emit the quality gate as SARIF 2.1.0 instead of the report |
| `--policy-dir` | — | Directory of compliance packs to evaluate (**runs shell** — see below) |
| `--max-cyclomatic` | — | Flag generated shell over this cyclomatic ceiling |

Detects:
- Unused machines (defined but not referenced by any resource)
- Resources without tags (when config has many resources)
- Duplicate content across file resources
- Dependencies on non-existent resources
- Package resources with empty package lists

It also runs the **quality gate** (`core::quality_gate`), the same evaluation
`forjar_lint` reports over MCP and `forjar apply --policy-check` blocks on:

| Rule | What it catches |
|------|-----------------|
| `FJQ-SH-<code>` | bashrs findings over the generated shell, at Warning and Error |
| `FJQ-SEC-001` | a secret that reaches a generated script |
| `FJQ-SEC-002` | an unencrypted secret in `content`, `command`, `source` or `environment` |
| `FJQ-CPX-001` | generated shell over `--max-cyclomatic` (advisory) |
| `FJQ-CMP-000` | a `--policy-dir` that exists and cannot be read — the gate could not see its packs |
| a policy/pack id | an in-config `policies:` rule or a `--policy-dir` compliance pack |

A value sealed as `ENC[age,<ciphertext>]` is ciphertext, not a plaintext
secret, and is not reported. Only Error-level findings block an apply;
`FJQ-CPX-001` is advisory, because the shell it scores is emitted by forjar's
codegen rather than written by the operator.

```bash
# SARIF for GitHub Code Scanning
forjar lint -f forjar.yaml --sarif > forjar.sarif

# Compliance packs plus a complexity ceiling
forjar lint -f forjar.yaml --policy-dir policies/ --max-cyclomatic 25
```

> **`--policy-dir` runs shell, and it is a CLI flag only.** A compliance pack
> rule of `type: script` is evaluated by handing its `script:` to `sh -c`, so
> pointing `lint` at a pack directory executes what the pack author wrote on
> the machine running `lint`. Point it only at a pack directory you trust.
>
> There is deliberately no matching parameter on the MCP, `forjar verb call`
> or HTTP surfaces. `forjar_lint` is `Effects::ReadOnly` and publishes
> `readOnlyHint: true`, and an agent reads that hint to decide it may call the
> tool unattended — so a parameter that makes the verb run a caller-named
> script would make the hint false, however the schema described it. An earlier
> revision of this page said the hint meant read-only *with respect to the
> fleet*; that reading is withdrawn (#356). `Effects::ReadOnly` means the
> invocation writes nothing anywhere, including the machine running it, and
> runs no subprocess somebody else chose — not one a caller names through a
> parameter, and since 1.21.1 not one the *config* declares either. See
> [MCP Server](#mcp-server) for the config half (forjar#372).
>
> Omitted — the default everywhere — no pack is read and no shell is run;
> in-config `policies:` are declarative and never execute anything.
>
> A policy directory that exists and **cannot be read** fails the gate with
> `FJQ-CMP-000` rather than passing it: zero visible packs is not evidence of
> compliance. A directory that is simply absent declares no packs and is fine,
> which is what `forjar apply --policy-check` sees by default.

With `--strict`, additionally enforces:
- **no_root_owner** — file resources owned by `root` must be tagged `system`
- **require_tags** — all resources must have at least one tag
- **no_privileged_containers** — container machines must not use `--privileged`
- **require_ssh_key** — non-local machines must have `ssh_key` configured

```bash
# Lint a config file
forjar lint -f forjar.yaml

# Strict mode with built-in policy rules
forjar lint -f forjar.yaml --strict

# JSON output for CI
forjar lint -f forjar.yaml --json
```

### `forjar rollback`

Rollback to a previous config revision from git history.

```bash
forjar rollback -f <FILE> [-n REVISION] [-m MACHINE] [--dry-run] [--state-dir DIR]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `-n, --revision` | `1` | How many git revisions back to rollback (HEAD~N) |
| `-m, --machine` | all | Filter to specific machine |
| `--dry-run` | false | Show what would change without applying |
| `--state-dir` | `state` | Directory for lock files |

Reads the previous `forjar.yaml` from `git show HEAD~N:<file>`, compares it to the current config, and re-applies the old config with `--force` to converge to the previous desired state.

```bash
# Preview what rollback would change
forjar rollback --dry-run

# Rollback to previous version
forjar rollback

# Rollback to 3 versions ago
forjar rollback -n 3

# Rollback specific machine only
forjar rollback -m web-server
```

### `forjar undo`

Active undo — revert to a previous generation by re-applying its config.

```bash
forjar undo -f <FILE> [--generations N] [-m MACHINE] [--dry-run] [--yes]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `--generations` | `1` | Number of generations to undo |
| `-m, --machine` | all | Filter to specific machine |
| `--dry-run` | false | Show what would change without executing |
| `--yes` | false | Confirm undo (required for execution) |
| `--resume` | false | Resume a partial undo |

Unlike `rollback` (which reads from git history), `undo` operates on generation snapshots stored in `state/generations/`. It shows the resource diff between the current and target generation, then restores lock files and re-applies with force.

> **`undo` needs `policy.snapshot_generations`.** Generations are recorded by
> `apply` only when the config sets that key — it is both the on-switch and the
> retention count. Without it no apply ever writes one, so `undo` can only
> refuse, however many times you apply:
>
> ```yaml
> policy:
>   snapshot_generations: 10   # keep the last 10; required for `forjar undo`
> ```
>
> The first apply after enabling records generation 0 (a snapshot of the state
> *before* that apply), so `undo` becomes usable from the second apply onward.

```bash
# Preview what undo would change
forjar undo --dry-run

# Undo last apply
forjar undo --yes

# Undo last 3 applies
forjar undo --generations 3 --yes

# Undo specific machine only
forjar undo -m web-server --yes
```

### `forjar anomaly`

Detect anomalous resource behavior from event history.

```bash
forjar anomaly [--state-dir DIR] [-m MACHINE] [--min-events N] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--state-dir` | `state` | Directory for lock files |
| `-m, --machine` | all | Filter to specific machine |
| `--min-events` | `3` | Minimum events to consider (ignore resources with fewer) |
| `--json` | false | Output as JSON |

Analyzes event logs using ML-inspired anomaly detection (FJ-051):
- **High churn**: Abnormally high converge frequency via isolation scoring
- **High failure rate**: Disproportionate failures via isolation scoring
- **Drift events**: Any drift detected in history

```bash
# Check all machines
forjar anomaly --state-dir state

# Lower threshold for small deployments
forjar anomaly --min-events 1

# JSON output for CI/monitoring
forjar anomaly --json

# Filter to specific machine
forjar anomaly -m web-server
```

### `forjar trace`

View trace provenance data from apply runs (FJ-050).

```bash
forjar trace [--state-dir DIR] [-m MACHINE] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--state-dir` | `state` | Directory for state/lock files |
| `-m, --machine` | all | Filter to specific machine |
| `--json` | false | Output as JSON |

Shows W3C-compatible trace spans recorded during `forjar apply`, including causal ordering via Lamport logical clocks, duration, exit codes, and resource metadata.

```bash
# View all traces
forjar trace --state-dir state

# View traces for specific machine
forjar trace -m web-server

# JSON output for analysis tools
forjar trace --json | jq '.spans[] | select(.exit_code != 0)'

# Find slowest resources
forjar trace --json | jq '.spans | sort_by(-.duration_us) | .[0:5]'
```

Example output:

```
Trace: 00000000000000005ce9737d21745945  (3 spans)
  [  1] web apply:data-dir — create ok (122.1ms)
  [  2] web apply:dev-tools — create ok (19.0s)
  [  3] web apply:tool-config — create ok (165.7ms)
```

### `forjar score`

Compute a multi-dimensional quality score for a config.

```bash
forjar score [--file FILE] [--status STATUS] [--idempotency CLASS] [--budget-ms MS] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--file, -f` | `forjar.yaml` | Config file path |
| `--status` | `qualified` | Recipe status: qualified, blocked, pending |
| `--idempotency` | `strong` | Idempotency class: strong, weak, eventual |
| `--budget-ms` | `0` | Performance budget (0 = no budget) |
| `--json` | false | Output as JSON |

Scores 8 dimensions (COR, IDM, PRF, SAF, OBS, DOC, RES, CMP), computes a weighted composite, and assigns a letter grade (A-F). Exit code 0 for grades A-C, exit code 1 for D-F.

```bash
# Static score (no runtime data)
forjar score --file examples/cookbook/01-developer-workstation.yaml

# JSON output for CI
forjar score --file forjar.yaml --json | jq '{grade, composite}'

# Check grade in CI (fails on D/F)
forjar score --file forjar.yaml || echo "Grade below threshold"
```

### `forjar migrate`

Migrate Docker resources to pepita kernel isolation.

```bash
forjar migrate -f <CONFIG> [-o <OUTPUT>]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | required | Input config file with Docker resources |
| `-o, --output` | none | Output file for migrated config (prints to stdout if omitted) |

Converts Docker container resources to pepita kernel isolation resources:
- Docker `image` → overlay_lower hint (with warning)
- Docker `ports` → `netns: true` (network namespace isolation)
- Docker `volumes` → bind mount warnings
- Docker `state: running` → `state: present`
- Docker `state: stopped` → `state: absent`
- Docker restart/environment → warnings with migration guidance

Non-Docker resources are passed through unchanged.

```bash
# Preview migration (stdout)
forjar migrate -f docker-infra.yaml

# Write migrated config to file
forjar migrate -f docker-infra.yaml -o pepita-infra.yaml

# Review warnings, then apply
forjar migrate -f docker-infra.yaml -o new.yaml
forjar validate -f new.yaml
forjar plan -f new.yaml
```

## Workspaces

Workspaces provide isolated state directories for multi-environment workflows. Each workspace stores state in `state/<workspace>/<machine>/`.

```bash
# Create and select a workspace
forjar workspace new staging
forjar workspace new production

# List workspaces (* = active)
forjar workspace list

# Switch workspace
forjar workspace select production

# Show current workspace
forjar workspace current

# Delete a workspace
forjar workspace delete staging --yes
```

### Using workspaces with commands

Use `-w <name>` to override the active workspace:

```bash
# Plan against staging state
forjar plan -f forjar.yaml -w staging

# Apply to production
forjar apply -f forjar.yaml -w production

# Drift check for staging
forjar drift -f forjar.yaml -w staging
```

The `{{params.workspace}}` template variable is automatically injected, enabling workspace-aware configs:

```yaml
resources:
  config:
    type: file
    machine: web
    path: "/etc/app/{{params.workspace}}.conf"
    content: "env={{params.workspace}}"
```

**Workspace resolution** (first match wins):

1. `-w <name>` flag on command
2. `.forjar/workspace` file (set by `workspace select`)
3. `"default"` (no workspace isolation)

## Policy Enforcement

Define policy rules in `forjar.yaml` to enforce standards at plan time:

```yaml
policies:
  - type: require
    message: "file resources must specify owner"
    resource_type: file
    field: owner

  - type: deny
    message: "files must not be owned by root"
    resource_type: file
    condition_field: owner
    condition_value: root

  - type: warn
    message: "all resources should be tagged"
    field: tags
```

```bash
# Check policies without applying
forjar policy -f forjar.yaml

# JSON output for CI
forjar policy -f forjar.yaml --json
```

Rule types:

| Type | Behavior |
|------|----------|
| `require` | Resource must have the `field` set. Blocks apply. |
| `deny` | Blocks if `condition_field == condition_value`. |
| `warn` | Advisory only. Logged but does not block. |

Filters: `resource_type` limits to one resource type; `tag` limits to resources with a specific tag.

## Triggers

Define `triggers:` on any resource to force re-apply when a dependency changes:

```yaml
resources:
  nginx-config:
    type: file
    machine: web
    path: /etc/nginx/nginx.conf
    content: |
      server { listen 80; }

  nginx-service:
    type: service
    machine: web
    name: nginx
    depends_on: [nginx-config]
    triggers: [nginx-config]
```

When `nginx-config` converges (content changed), `nginx-service` is forced to re-apply even if its own state hasn't changed. This is the general-purpose version of the service-specific `restart_on` field — it works on **any** resource type.

Key differences:

| Feature | `depends_on` | `restart_on` | `triggers` |
|---------|-------------|-------------|------------|
| Purpose | Execution order | Service restart | Force re-apply |
| Scope | All types | Services only | All types |
| Effect | Runs first | Restarts service | Re-applies resource |

Multiple triggers are supported: `triggers: [config-a, config-b]` fires if **either** source converges.

## Notification Hooks

Configure `policy.notify` to run shell commands after apply or drift events:

```yaml
policy:
  notify:
    on_success: "curl -X POST https://hooks.slack.com/... -d '{\"text\": \"{{machine}}: {{converged}} converged\"}'"
    on_failure: "echo 'ALERT: {{machine}} failed {{failed}} resources' | mail -s 'forjar failure' ops@example.com"
    on_drift: "echo 'Drift detected on {{machine}}: {{drift_count}} resources' >> /var/log/drift.log"
```

Template variables:

| Hook | Variables |
|------|-----------|
| `on_success` | `{{machine}}`, `{{converged}}`, `{{unchanged}}`, `{{failed}}` |
| `on_failure` | `{{machine}}`, `{{converged}}`, `{{unchanged}}`, `{{failed}}` |
| `on_drift` | `{{machine}}`, `{{drift_count}}` |

Notification hooks are **advisory** — failures are logged as warnings but do not affect the exit code. Hooks run per machine after apply/drift completes.

## Data Sources

Define external data sources in the `data:` block. Values are resolved once at plan time and available as `{{data.key}}` templates:

```yaml
data:
  hostname:
    type: command
    value: "hostname -f"
  app_version:
    type: file
    value: "VERSION"
    default: "0.0.0"
  dns_addr:
    type: dns
    value: "api.example.com"
    default: "127.0.0.1"

resources:
  config:
    type: file
    machine: web
    path: /etc/app/config.yaml
    content: |
      hostname: {{data.hostname}}
      version: {{data.app_version}}
      api_addr: {{data.dns_addr}}
```

Data source types:

| Type | Behavior |
|------|----------|
| `file` | Read file contents (trimmed). Falls back to `default` if missing. |
| `command` | Run shell command, capture stdout (trimmed). Falls back to `default` on failure. |
| `dns` | Resolve hostname to IP address. Falls back to `default` on failure. |

Data sources are evaluated before template resolution, so `{{data.*}}` variables work anywhere `{{params.*}}` works.

## Environment Files

Use `--env-file` to load param overrides from an external YAML file. This enables
environment-specific configurations without modifying `forjar.yaml`:

```yaml
# envs/production.yaml
data_dir: /mnt/prod/data
log_level: warn
replicas: "3"

# envs/staging.yaml
data_dir: /tmp/staging
log_level: debug
replicas: "1"
```

```bash
# Plan with production params
forjar plan -f forjar.yaml --env-file envs/production.yaml

# Apply staging
forjar apply -f forjar.yaml --env-file envs/staging.yaml

# Drift check with production params
forjar drift -f forjar.yaml --env-file envs/production.yaml --state-dir state
```

**Param precedence** (last wins):

1. `params:` in `forjar.yaml` (base defaults)
2. `--env-file` values (environment overrides)
3. `--param KEY=VALUE` flags (CLI overrides)

## Command Cheat Sheet

Quick reference for the most common workflows:

```bash
# First time setup
forjar init my-project
cd my-project

# Edit → Validate → Plan → Apply cycle
$EDITOR forjar.yaml
forjar validate -f forjar.yaml
forjar plan -f forjar.yaml --state-dir state/
forjar apply -f forjar.yaml --state-dir state/

# Verify idempotency (should report 0 converged)
forjar apply -f forjar.yaml --state-dir state/

# Check for unauthorized changes
forjar drift -f forjar.yaml --state-dir state/

# View what happened
forjar history --state-dir state/ -n 10
forjar status --state-dir state/

# Debug a specific resource
forjar show -f forjar.yaml -r <resource-id> --json
forjar plan -f forjar.yaml --output-dir /tmp/scripts/

# Clean up / format
forjar fmt -f forjar.yaml
forjar lint -f forjar.yaml
```

## Pipeline Patterns

### CI Validation Gate

Run in CI before merging config changes:

```bash
#!/bin/bash
set -euo pipefail

# Validate config syntax and structure
forjar validate -f forjar.yaml

# Lint for style issues
forjar lint -f forjar.yaml

# Preview changes (informational)
forjar plan -f forjar.yaml --state-dir state/

# Check for formatting issues
forjar fmt -f forjar.yaml --check
```

### Production Deploy Pipeline

```bash
#!/bin/bash
set -euo pipefail

# 1. Check for drift before applying
forjar drift -f forjar.yaml --state-dir state/ || {
    echo "Drift detected — review before deploying"
    exit 1
}

# 2. Apply changes
forjar apply -f forjar.yaml --state-dir state/

# 3. Verify state
forjar status --state-dir state/

# 4. Commit state changes
git add state/
git commit -m "forjar: deploy $(date -I)"
```

### Scheduled Drift Monitor

```bash
#!/bin/bash
# Run via cron or systemd timer

forjar drift -f forjar.yaml --state-dir state/ \
  --alert-cmd "/opt/scripts/notify.sh" \
  --json > /var/log/forjar-drift.json 2>&1

# any drift exits 1 — no flag needed
# --alert-cmd runs notify script with $FORJAR_DRIFT_COUNT
```

## Global Flags

These flags work with all commands:

| Flag | Description |
|------|-------------|
| `-f, --file` | Path to forjar.yaml config file |
| `--state-dir` | Path to state directory (default: `state`) |
| `-m, --machine` | Filter to specific machine |
| `-r, --resource` | Filter to specific resource |
| `-t, --tag` | Filter to resources with specific tag |
| `--json` | Output in JSON format (for scripting) |
| `--verbose` | Increase output verbosity |
| `--quiet` | Suppress non-error output |

## Exit Codes

| Code | Meaning |
|------|---------|
| 0 | Success (no errors, no drift) |
| 1 | Error (validation failure, apply failure, drift detected, unformatted file with `fmt --check`) |

## Command Reference

### forjar validate

Validates configuration without touching any machine. Checks:
- YAML syntax
- Schema compliance (version, machines, resources)
- Resource type-specific field requirements
- Machine references
- Dependency graph (cycles, unknown refs, self-deps)
- Recipe expansion and input validation

```bash
# Validate a config file
forjar validate -f forjar.yaml

# Validate with verbose output (shows expanded resources)
forjar validate -f forjar.yaml --verbose

# Validate in CI (non-zero exit on failure)
forjar validate -f forjar.yaml || exit 1
```

### forjar plan

Shows what would change without applying. Compares desired state hashes against the lock file:

```bash
# Basic plan
forjar plan -f forjar.yaml --state-dir state/

# Plan specific machine
forjar plan -f forjar.yaml --state-dir state/ -m web-server

# Plan with JSON output
forjar plan -f forjar.yaml --state-dir state/ --json

# Plan only tagged resources
forjar plan -f forjar.yaml --state-dir state/ --tag critical
```

Plan output symbols:
- `+` — Resource will be created (no previous hash)
- `~` — Resource will be updated (hash changed)
- `-` — Resource will be destroyed (state: absent)
- ` ` — Resource is unchanged (hash matches)

### forjar apply

Executes the plan — converges infrastructure to desired state:

```bash
# Standard apply
forjar apply -f forjar.yaml --state-dir state/

# Force re-apply everything (ignore hash comparison)
forjar apply -f forjar.yaml --state-dir state/ --force

# Dry run — show plan only, don't execute
forjar apply -f forjar.yaml --state-dir state/ --dry-run

# Apply with timeout (per-resource)
forjar apply -f forjar.yaml --state-dir state/ --timeout 120

# Apply specific resource only
forjar apply -f forjar.yaml --state-dir state/ -r nginx-config
```

### forjar apply --report

Print per-resource timing report after apply:

```bash
forjar apply -f forjar.yaml --report
```

Shows resource ID, type, status, and duration for each resource. Combine with `--json` for machine-readable output that includes a `resource_reports` array. Apply reports are also persisted to `state/<machine>/last-apply.yaml`.

### forjar drift

Detects unauthorized changes by comparing live state to lock file:

```bash
# Basic drift check
forjar drift -f forjar.yaml --state-dir state/

# Any drift exits 1 — the same command is the CI gate
forjar drift -f forjar.yaml --state-dir state/

# Full drift (re-query all resource types via transport)
forjar drift -f forjar.yaml --state-dir state/ --full

# Auto-remediate (re-apply drifted resources)
forjar drift -f forjar.yaml --state-dir state/ --auto-remediate

# With custom alert
forjar drift -f forjar.yaml --state-dir state/ --alert-cmd ./notify.sh
```

### forjar anomaly

Analyzes event log history for suspicious patterns:

```bash
# Run anomaly detection
forjar anomaly --state-dir state/

# JSON output for monitoring integration
forjar anomaly --state-dir state/ --json
```

### forjar history

Shows the event log for a machine:

```bash
# Last 10 events
forjar history --state-dir state/

# Last 50 events for specific machine
forjar history --state-dir state/ -m web-server -n 50

# JSON output
forjar history --state-dir state/ --json
```

### forjar graph

Generates a dependency graph in Mermaid format:

```bash
# Output Mermaid diagram
forjar graph -f forjar.yaml

# Render in terminal (requires mmdc/mermaid-cli)
forjar graph -f forjar.yaml | mmdc -o graph.png

# Breadth-first traversal order (topological BFS)
forjar graph -f forjar.yaml --breadth-first

# Depth-first traversal order
forjar graph -f forjar.yaml --depth-first

# JSON output for tooling
forjar graph -f forjar.yaml --breadth-first --json
```

### forjar validate --check-cron-syntax

Validates cron schedule expressions in all resources with a `schedule:` field:

```bash
forjar validate -f forjar.yaml --check-cron-syntax
```

Checks each cron field against its valid range (minute 0-59, hour 0-23, day 1-31, month 1-12, weekday 0-6). Reports invalid fields with the resource name.

### forjar status --resource-health / --machine-health-summary

Per-resource and per-machine health views:

```bash
# Per-resource health (converged/failed/drifted)
forjar status --state-dir state/ --resource-health

# Per-machine health summary with percentages
forjar status --state-dir state/ --machine-health-summary

# JSON output for monitoring
forjar status --state-dir state/ --machine-health-summary --json
```

### forjar apply --notify-ntfy / --only-machine

Push notifications and machine targeting:

```bash
# Send apply events to ntfy.sh topic
forjar apply -f forjar.yaml --notify-ntfy my-infra-alerts

# Apply only to a specific machine
forjar apply -f forjar.yaml --only-machine web-server
```

### forjar fmt

Formats forjar.yaml for consistent style:

```bash
# Format in-place
forjar fmt -f forjar.yaml

# Check formatting (CI mode — non-zero exit if unformatted)
forjar fmt -f forjar.yaml --check
```

## Shell Completion

### Bash

```bash
# Generate completion script
forjar completion bash > /etc/bash_completion.d/forjar

# Or in user directory
forjar completion bash > ~/.local/share/bash-completion/completions/forjar
```

### Zsh

```zsh
# Generate completion script
forjar completion zsh > ~/.zfunc/_forjar

# Add to .zshrc
fpath=(~/.zfunc $fpath)
autoload -Uz compinit && compinit
```

### Fish

```fish
forjar completion fish > ~/.config/fish/completions/forjar.fish
```

## Environment Variables

| Variable | Description |
|----------|-------------|
| `FORJAR_SECRET_*` | Secret values referenced by `{{secrets.X}}` templates |
| `FORJAR_CONFIG` | Default config file path (alternative to `-f`) |
| `FORJAR_STATE_DIR` | Default state directory (alternative to `--state-dir`) |
| `FORJAR_LOG_LEVEL` | Log verbosity: `error`, `warn`, `info`, `debug`, `trace` |
| `NO_COLOR` | Disable colored output (standard convention) |

## Command Patterns

### Pipeline Workflows

Chain commands for common workflows:

```bash
# Validate → Plan → Apply (full pipeline)
forjar validate -f forjar.yaml && \
forjar plan -f forjar.yaml --state-dir state/ && \
forjar apply -f forjar.yaml --state-dir state/

# Drift check → Auto-remediate
forjar drift -f forjar.yaml --state-dir state/ || \
forjar apply -f forjar.yaml --state-dir state/ --force
```

### Multi-Environment Management

```bash
# Apply to staging first, then production
forjar apply -f forjar.yaml --state-dir state-staging/ -p env=staging
forjar drift -f forjar.yaml --state-dir state-staging/
# If staging looks good:
forjar apply -f forjar.yaml --state-dir state-production/ -p env=production
```

### Script Auditing

```bash
# Export all scripts for security review
forjar plan -f forjar.yaml --output-dir /tmp/audit/

# Review specific resource scripts
cat /tmp/audit/check_nginx-conf.sh
cat /tmp/audit/apply_nginx-conf.sh

# Run a check script manually
bash /tmp/audit/check_nginx-conf.sh && echo "Already converged" || echo "Needs apply"
```

### Selective Application

```bash
# Apply only to specific machine
forjar apply -f forjar.yaml --state-dir state/ -m web-server

# Apply only tagged resources
forjar apply -f forjar.yaml --state-dir state/ --tag critical

# Apply only specific resource
forjar apply -f forjar.yaml --state-dir state/ -r nginx-conf
```

### Import and Bootstrap

```bash
# Import existing machine state (no changes made)
forjar import -f forjar.yaml -m web-01 --state-dir state/

# Initialize a new project
forjar init ./my-infra
cd my-infra
# Edit forjar.yaml, then:
forjar validate -f forjar.yaml
forjar apply -f forjar.yaml --state-dir state/
```

## Exit Codes

| Code | Meaning |
|------|---------|
| 0 | Success |
| 1 | Error (validation, apply failure, etc.) — and a `drift` verdict: any DRIFTED line exits 1 on every run, no flag (PMAT-562) |

Scripts can use exit codes for automation:

```bash
if forjar drift -f forjar.yaml --state-dir state/ 2>/dev/null; then
    echo "No drift detected"
else
    echo "Drift found — reconverging"
    forjar apply -f forjar.yaml --state-dir state/
fi
```

## bashrs Lint Integration

Starting with FJ-036, `forjar lint` includes **bashrs script diagnostics** alongside the config-level lint checks described above. When you run `forjar lint`, forjar generates all three scripts (check, apply, state_query) for every resource in the config and runs each through the bashrs linter. The results are merged into the lint report.

### What Gets Checked

For each resource in the config, forjar calls `codegen::check_script`, `codegen::apply_script`, and `codegen::state_query_script` to produce the shell scripts that would be executed during `forjar apply`. Each script is then passed to `purifier::lint_script()`, which runs the bashrs linter and returns diagnostics with severity levels and diagnostic codes.

Error-severity diagnostics are reported individually by resource and script kind. Warning-severity diagnostics are counted in aggregate. The summary line at the end shows total errors and warnings across all resources.

### Diagnostic Code Prefixes

bashrs diagnostics use prefixed codes that indicate the category of the finding:

| Prefix | Category | Meaning |
|--------|----------|---------|
| **SEC** | Security | Injection risk, unquoted variable expansion, unsafe eval patterns |
| **DET** | Determinism | Non-deterministic commands (date, random, pid) that break reproducibility |
| **IDEM** | Idempotency | Operations that create or modify without checking current state first |
| **SC** | ShellCheck | Standard ShellCheck-equivalent rules (SC2162, SC2086, etc.) |

SEC-prefixed findings identify shell injection vectors and unsafe variable handling. DET-prefixed findings flag commands whose output varies between runs, which matters for hash-based drift detection. IDEM-prefixed findings flag operations that are not idempotent, meaning running them twice may produce different results.

### Example Output

Running `forjar lint` on a config with package and file resources:

```
$ forjar lint -f forjar.yaml
  warn: bashrs: web-packages/apply [SEC002] unquoted variable: $SUDO
  warn: bashrs: deploy-user/apply [SEC002] unquoted variable: $SUDO
  warn: bashrs script lint: 0 error(s), 4 warning(s) across 6 resources

Lint: 3 warning(s)
```

In this example, the SEC002 warnings come from the `$SUDO` privilege escalation pattern used by package, user, cron, and network resource handlers. This pattern is intentional -- when `$SUDO` is empty (running as root), the empty expansion causes it to disappear cleanly. bashrs reports it as a warning rather than an error because the pattern is recognized as safe.

Handlers that produce zero-diagnostic scripts include file, directory, symlink, service, and mount. These handlers use only static, single-quoted arguments with no dynamic variable expansion.

### JSON Output

With `--json`, bashrs diagnostics appear in the `findings` array alongside config-level warnings:

```bash
forjar lint -f forjar.yaml --json
```

```json
{
  "warnings": 3,
  "findings": [
    "bashrs: web-packages/apply [SEC002] unquoted variable: $SUDO",
    "bashrs: deploy-user/apply [SEC002] unquoted variable: $SUDO",
    "bashrs script lint: 0 error(s), 4 warning(s) across 6 resources"
  ]
}
```

### CI Integration

In CI pipelines, `forjar lint` returns exit code 0 even when warnings are present (warnings are informational). To fail on any bashrs error-severity finding, combine lint with validation:

```bash
# Validate structure + lint for style and script safety
forjar validate -f forjar.yaml && forjar lint -f forjar.yaml
```

If bashrs reports Error-severity diagnostics (as opposed to warnings), those are included as individual lint findings. Since `forjar apply` also validates scripts before execution via `validate_script()`, Error-severity bashrs findings will block apply regardless, but catching them at lint time provides earlier feedback.

## Exit Code Reference

Forjar uses structured exit codes to distinguish error categories. The main binary classifies errors and returns the appropriate code.

| Code | Meaning | Example |
|------|---------|---------|
| 0 | Success — all resources converged | `apply`, `validate`, `plan` |
| 1 | General error; a `drift` verdict (reject) | Unexpected failures, I/O errors; `drift` with any DRIFTED line, on every run |
| 2 | Partial failure — some resources failed; a `drift` DECLINE — 0 of N declared resources inspected (PMAT-564) | `apply` with mixed results; `drift -f X` where no lock holds X's resources |
| 3 | Configuration error — invalid YAML or missing fields | `validate`, `plan` |
| 4 | Connection error — SSH or container transport; `drift` that could not measure a resource and found no drift | `apply`, `drift` |
| 5 | A saved list may not be used | `find --db` with a list older than `--max-age`, or of another root or file system |
| 10 | Reserved (`ErrorClass::Drift`); no command emits it | — |

Until 1.31.0 a drift verdict reached the exit code only with `--tripwire` —
`Drift detected: 2 resource(s)` followed by `rc=0` was measured on the fleet
(paiml/infra#605). The flag is still accepted and changes nothing (PMAT-562).

### Per-Command Details

| Command | Exit 0 | Exit 1 | Exit 2 |
|---------|--------|--------|--------|
| `init` | Project initialized | Directory creation failed | -- |
| `validate` | Config is valid | Parse error, schema violation, cycle detected | -- |
| `plan` | Plan generated | Config invalid, state directory unreadable | -- |
| `apply` | All resources converged or unchanged | Any resource failed, config invalid, transport error | -- |
| `drift` | No drift found | Drift detected (any run); config invalid, state unreadable | Declined: inspected 0 of N declared (4: a resource could not be measured and none drifted) |
| `status` | Status displayed | State directory missing or unreadable | -- |
| `history` | Events displayed | Event log missing or corrupt | -- |
| `show` | Resolved config displayed | Config invalid, template resolution failure | -- |
| `graph` | Graph generated | Config invalid | -- |
| `destroy` | Resources removed | `--yes` not provided, transport error | -- |
| `import` | Config generated | Connection failed, scan error | -- |
| `diff` | Diff displayed | State directories missing or unreadable | -- |
| `check` | All checks passed | Any check failed, transport error | -- |
| `fmt` | File formatted (or already formatted) | Parse error; unformatted file with `--check` | -- |
| `lint` | Lint completed (warnings are informational) | Config invalid | -- |
| `rollback` | Rollback applied | Git history unavailable, apply failure | -- |
| `anomaly` | Analysis completed | State directory unreadable | -- |

### Scripting with Exit Codes

```bash
# Gate deployment on validation + drift check
forjar validate -f forjar.yaml || exit 1
forjar drift -f forjar.yaml
case $? in
    0) echo "Clean — proceeding with deploy" ;;
    1) echo "Drift detected, or drift could not run — read the output"; exit 1 ;;
    2) echo "Declined: none of the declared resources are in the lock — apply first"; exit 1 ;;
    4) echo "A machine could not be measured — not a pass"; exit 1 ;;
    *) echo "Error running drift check"; exit 1 ;;
esac
forjar apply -f forjar.yaml
```

A drift verdict and a tool error share exit 1: both are a reject, and the
output says which. `--json` carries `drift_count` for a script that needs the
distinction.

### `forjar mcp`

Start the MCP (Model Context Protocol) server using pforge. This enables
AI agents to manage infrastructure through the same validated pipeline.

```bash
forjar mcp
```

The server runs on stdio transport and exposes 12 tools:
`forjar_validate`, `forjar_plan`, `forjar_drift`, `forjar_lint`,
`forjar_graph`, `forjar_show`, `forjar_status`, `forjar_trace`,
`forjar_anomaly`, `forjar_remediate`, `forjar_audit`, `forjar_workspace`.
`forjar verb list` is the authoritative set; a list typed into a document
drifts, and this one already has.

All twelve are read-only, and both `forjar mcp --schema` and the RUNNING server report `readOnlyHint: true` for each. Until paiml/forjar#375 only `--schema` did: over real stdio every tool object was `['description', 'inputSchema', 'name']`, so a connected agent learned the property from these docs or not at all. `outputSchema` stays on `--schema` only: under MCP 2025-06-18 publishing one obligates the server to return `structuredContent`, which the runtime sends only for widget tools, and the official MCP client refuses every call to a tool that promises it and does not deliver. Since 1.21.1 (forjar#372) the property also
means **they do not run what the config declares**. `forjar_plan` used to
execute the config's `ambient_inputs` commands, `sops`/`op` for
`secrets.provider`, and `output_equivalence` normalisers, so pointing an agent
at an untrusted repository executed that repository. It now plans with those
three stripped and lists them in `unattended_skipped`, which makes the result
lock-relative for them. `forjar plan` on the CLI is unaffected and still probes.

The same contract binds the tool *schemas*, from the other side: no parameter
of a ReadOnly tool may make forjar run a caller-named script either. That is
why `--policy-dir`, which hands a compliance pack's `script:` to `sh -c`, is a
CLI flag on [`forjar lint`](#forjar-lint) with no MCP, `verb call` or HTTP
counterpart (#356). Put together, `readOnlyHint: true` here means the
invocation writes nothing anywhere — the machine running it included — and
executes nothing that a caller or a config author chose.

Configure in your MCP client:

```json
{
  "mcpServers": {
    "forjar": {
      "command": "forjar",
      "args": ["mcp"]
    }
  }
}
```

Export tool schemas as JSON (for external consumers, IDEs, documentation):

```bash
forjar mcp --schema
```

Print it, do not check it in. `docs/mcp-schema.json` used to be exactly that
redirect committed, and it went stale the moment the verb table changed: it
advertised nine tools at 1.20.1 while the server exposed twelve, and neither the
compiler nor CI could see the difference (paiml/forjar#371). The command is
derived from `verb_table!` and is always current; a copy of its output can only
drift from it.

See Architecture chapter for full tool reference and handler details.

### `forjar bench`

Run inline performance benchmarks that validate spec §9 targets.

```bash
forjar bench
forjar bench --iterations 10000
forjar bench --json
```

| Flag | Description |
|------|-------------|
| `--iterations N` | Iterations per benchmark (default: 1000) |
| `--json` | Output results as JSON |

Benchmarks:
- **validate** — Parse + validate a 3-machine, 20-resource config
- **plan** — Full plan pipeline: parse → DAG → diff
- **drift** — Load lock + drift detection on 100 resources
- **blake3** — BLAKE3 hash of a 4KB string

Example output:

```
Forjar Performance Benchmarks (1000 iterations)

  Operation                         Average       Target
  --------------------------------------------------------
  validate (3m, 20r)                 62.0µs       < 10ms
  plan (3m, 20r)                     84.0µs         < 2s
  drift (100 resources)             356.0µs         < 1s
  blake3 hash (4KB)                   0.5µs        < 1µs
```

### `forjar state-list`

Tabular view of all resources in state with type, status, hash prefix, and timestamp.

```bash
forjar state-list
forjar state-list --machine web01
forjar state-list --json
```

| Flag | Description |
|------|-------------|
| `--state-dir PATH` | State directory (default: `state`) |
| `--machine NAME` | Filter to specific machine |
| `--json` | Output as JSON array |

### `forjar state-mv`

Rename a resource in state without re-applying. Preserves hash and metadata.

```bash
forjar state-mv old-resource-id new-resource-id
forjar state-mv old-name new-name --machine web01
```

| Flag | Description |
|------|-------------|
| `--state-dir PATH` | State directory (default: `state`) |
| `--machine NAME` | Target specific machine |

### `forjar state-rm`

Remove a resource from state without destroying it on the machine.

```bash
forjar state-rm deprecated-resource
forjar state-rm old-config --machine web01
forjar state-rm legacy --force
```

| Flag | Description |
|------|-------------|
| `--state-dir PATH` | State directory (default: `state`) |
| `--machine NAME` | Target specific machine |
| `--force` | Skip dependency check |

### `forjar output`

Show resolved output values from the `outputs:` block in forjar.yaml.

```bash
forjar output                    # all outputs
forjar output app_url            # single key
forjar output --json             # JSON format
forjar output -f other.yaml      # different config
```

| Flag | Description |
|------|-------------|
| `-f PATH` | Path to forjar.yaml (default: `forjar.yaml`) |
| `--json` | Output as JSON |

Output values support `{{params.*}}` and `{{machine.NAME.FIELD}}` template variables, resolved at display time.

### `forjar lock`

Generate a lock file from config without applying anything to machines. Resolves templates, computes BLAKE3 hashes for all desired-state resources, and writes the lock file. Use `--verify` in CI to assert that the committed lock matches the current config.

```bash
forjar lock -f forjar.yaml                  # generate lock files
forjar lock -f forjar.yaml --verify         # verify lock matches config (exit 1 on mismatch)
forjar lock -f forjar.yaml --json           # JSON output
```

| Flag | Description |
|------|-------------|
| `-f PATH` | Path to forjar.yaml (default: `forjar.yaml`) |
| `--state-dir PATH` | State directory to write lock files into (default: `state`) |
| `--verify` | Compare computed hashes against existing lock; exit 1 if mismatch |
| `--json` | Output as JSON |

### `forjar lock-sign`

Sign lock files with HMAC for tamper detection.

```bash
forjar lock-sign --state-dir <DIR> --key file:<PATH>|env:<VAR> [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--state-dir` | `state` | State directory |
| `--key` | required | Signing key |
| `--json` | false | JSON output |

Signs each machine's lock file by computing BLAKE3(content + key) and writing the signature to `{machine}/lock.sig`.

### `forjar lock-verify-sig`

Verify lock file HMAC signatures.

```bash
forjar lock-verify-sig --state-dir <DIR> --key file:<PATH>|env:<VAR> [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--state-dir` | `state` | State directory |
| `--key` | required | Signing key |
| `--json` | false | JSON output |

Re-computes BLAKE3(content + key) and compares against stored signatures. Reports pass/fail per machine.

### `forjar lock-verify-chain`

Verify the chain of custody of every machine's lock signature.

```bash
forjar lock-verify-chain --state-dir <DIR> --key file:<PATH>|env:<VAR> [--json]
forjar lock-verify-chain --state-dir <DIR> --presence-only [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--state-dir` | `state` | State directory |
| `--key` | none | Signing key `lock-sign` used, as `file:<PATH>` or `env:<VAR>`; verifies each signature against its lock. A bare literal is deprecated — it is visible in `ps` — and is removed in 2.0.0 |
| `--presence-only` | false | Only check that a well-formed signature exists; does NOT verify custody |
| `--json` | false | JSON output |

Exits non-zero when any link is broken: a signature that is missing, malformed, or does not cover its lock; a signature whose lock has been deleted; a state directory that is empty or does not exist. A bare invocation (neither `--key` nor `--presence-only`) is refused rather than answered — without the key there is nothing to verify against, and a check that cannot fail is not a check.

### `forjar lock-rotate-keys`

Rotate lock file signing keys.

```bash
forjar lock-rotate-keys --state-dir <DIR> --old-key file:<PATH> --new-key file:<PATH> [--json]
```

Verifies the old key matches existing signatures before rotating. If the old key doesn't match, rotation is aborted to prevent accidental key loss.

### `forjar lock-compact-all`

Compact all machines' lock files at once.

```bash
forjar lock-compact-all --state-dir <DIR> [--json]
```

Runs lock compaction across every machine in the state directory. Removes stale resource entries.

### `forjar lock-history`

Show lock file change history.

```bash
forjar lock-history --state-dir <DIR> [--limit N] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--state-dir` | `state` | State directory |
| `--limit` | `20` | Maximum entries to show |
| `--json` | false | JSON output |

### `forjar lock-tag`

Add metadata tags to lock files.

```bash
forjar lock-tag --state-dir <DIR> --tag <NAME> --value <VALUE> [--json]
```

### `forjar lock-migrate`

Migrate lock file schema between versions.

```bash
forjar lock-migrate --state-dir <DIR> --from-version <VER> [--json]
```

### `forjar lock-verify-schema`

Verify lock file schema version compatibility.

```bash
forjar lock-verify-schema --state-dir <DIR> [--json]
```

Checks each lock file's schema version against the expected version (1.0). Reports mismatches.

### `forjar snapshot`

Save, list, and restore named state snapshots for safe rollbacks and checkpoint-based workflows.

#### Save a snapshot

```bash
forjar snapshot save pre-upgrade
forjar snapshot save production-2024-02-26
forjar snapshot save --state-dir /var/forjar/state backup-name
```

Copies the entire `state/` directory to `state/snapshots/<name>/`, preserving lock files and event logs for later restore.

#### List available snapshots

```bash
forjar snapshot list
forjar snapshot list --json
```

Shows all snapshots with creation timestamps. Sample output:

```
Snapshots:
  pre-upgrade           created 2024-02-26 14:32:15
  production-2024-02-26 created 2024-02-26 13:45:22
```

#### Restore a snapshot

```bash
forjar snapshot restore pre-upgrade
forjar snapshot restore production-2024-02-26 --state-dir /var/forjar/state
```

Replaces the current `state/` with the saved snapshot. The previous state is preserved in `state/snapshots/_previous/` for emergency recovery.

#### Delete a snapshot

```bash
forjar snapshot delete pre-upgrade
forjar snapshot delete old-backup --force
```

Removes a snapshot. Use `--force` to skip confirmation.

| Flag | Description |
|------|-------------|
| `--state-dir PATH` | State directory (default: `state`) |
| `--json` | Output as JSON |
| `--force` | Skip confirmation prompts |

**Use case**: Before a major config change, save a snapshot. If the apply fails or causes issues, restore the snapshot to revert state without re-running the previous converge.

`forjar lock` is useful in CI pipelines where you want to pre-compute and commit the expected lock file, then verify on each run that config and lock stay in sync — without executing any apply against real machines.

### `forjar schema`

Export the JSON Schema for `forjar.yaml` to stdout. The schema describes every valid field, type, and constraint for machines, resources, and policy configuration.

```bash
forjar schema
```

No arguments or flags are required. The schema is printed as JSON to stdout.

#### Use Cases

**Save to file for IDE integration:**

```bash
forjar schema > forjar-schema.json
```

**VS Code YAML extension** — add to `.vscode/settings.json`:

```json
{
  "yaml.schemas": {
    "./forjar-schema.json": "forjar.yaml"
  }
}
```

This gives you inline validation, field completion, and hover documentation as you edit `forjar.yaml`.

**CI validation** — validate config against the schema without connecting to machines:

```bash
forjar schema > /tmp/schema.json
# Use any JSON Schema validator
```

The schema covers the complete `ForjarConfig` structure: `version`, `name`, `description`, `params`, `machines`, `resources` (all 11 types with their fields), `policy`, `recipes`, and `includes`.

### Phase 67 — Advanced Graph Analysis & Fleet Monitoring (FJ-797→FJ-804)

**Orphan Resources** (FJ-797): Detect resources not part of any dependency chain.

```bash
forjar validate -f forjar.yaml --check-orphan-resources
forjar validate -f forjar.yaml --check-orphan-resources --json
```

**Machine Architecture Validation** (FJ-801): Verify machine arch fields are valid.

```bash
forjar validate -f forjar.yaml --check-machine-arch
forjar validate -f forjar.yaml --check-machine-arch --json
```

**Strongly Connected Components** (FJ-799): Find cycles using Tarjan's SCC algorithm.

```bash
forjar graph -f forjar.yaml --strongly-connected
forjar graph -f forjar.yaml --strongly-connected --json-output
```

**Dependency Matrix CSV** (FJ-803): Export dependency matrix as CSV.

```bash
forjar graph -f forjar.yaml --dependency-matrix-csv
forjar graph -f forjar.yaml --dependency-matrix-csv --json-output
```

**Apply Success Rate** (FJ-800): Show success/failure ratio per machine.

```bash
forjar status --state-dir state --apply-success-rate
forjar status --state-dir state --apply-success-rate --json
```

**Error Rate** (FJ-802): Show error rate per machine.

```bash
forjar status --state-dir state --error-rate
forjar status --state-dir state --error-rate --json
```

**Fleet Health Summary** (FJ-804): Aggregated fleet health overview.

```bash
forjar status --state-dir state --fleet-health-summary
forjar status --state-dir state --fleet-health-summary --json
```

### Phase 68 — Fleet Intelligence & Advanced Validation (FJ-805→FJ-812)

**Validate — resource health conflicts (FJ-805)**

```bash
forjar validate -f forjar.yaml --check-resource-health-conflicts
forjar validate -f forjar.yaml --check-resource-health-conflicts --json
```

**Validate — resource overlap detection (FJ-809)**

```bash
forjar validate -f forjar.yaml --check-resource-overlap
forjar validate -f forjar.yaml --check-resource-overlap --json
```

**Status — machine convergence history (FJ-806)**

```bash
forjar status --state-dir state --machine-convergence-history
forjar status --state-dir state --machine-convergence-history --machine web
```

**Status — drift history timeline (FJ-810)**

```bash
forjar status --state-dir state --drift-history
forjar status --state-dir state --drift-history --json
```

**Status — resource failure rate (FJ-812)**

```bash
forjar status --state-dir state --resource-failure-rate
forjar status --state-dir state --resource-failure-rate --json
```

**Graph — weighted dependency edges (FJ-807)**

```bash
forjar graph -f forjar.yaml --resource-weight
forjar graph -f forjar.yaml --resource-weight --json-output
```

**Graph — dependency depth per resource (FJ-811)**

```bash
forjar graph -f forjar.yaml --dependency-depth-per-resource
forjar graph -f forjar.yaml --dependency-depth-per-resource --json-output
```

**Apply — PagerDuty notifications (FJ-808)**

```bash
forjar apply -f forjar.yaml --notify-pagerduty <ROUTING_KEY>
```

### Phase 69 — Operational Insights & Governance (FJ-813→FJ-820)

**Validate — tag convention enforcement (FJ-813)**

```bash
forjar validate -f forjar.yaml --check-resource-tags
# Tag convention issues (2):
#   config-file — no tags assigned
#   data-dir — no tags assigned
```

**Status — last apply per machine (FJ-814)**

```bash
forjar status --state-dir state/ --machine-last-apply
# Last apply per machine:
#   web-server — 2026-02-28T10:30:00Z
```

**Graph — fan-in per resource (FJ-815)**

```bash
forjar graph -f forjar.yaml --resource-fanin
# Fan-in per resource:
#   base-packages — 3 dependents
#   config-file — 0 dependents
```

**Apply — Discord webhook notifications (FJ-816)**

```bash
forjar apply -f forjar.yaml --notify-discord-webhook <WEBHOOK_URL>
```

**Validate — state consistency check (FJ-817)**

```bash
forjar validate -f forjar.yaml --check-resource-state-consistency
# All resource states are consistent with their types.
```

**Status — fleet drift summary (FJ-818)**

```bash
forjar status --state-dir state/ --fleet-drift-summary
# Fleet drift summary:
#   web-server — 1/5 drifted (20.0%)
```

**Graph — isolated subgraphs (FJ-819)**

```bash
forjar graph -f forjar.yaml --isolated-subgraphs
# Isolated subgraphs (2):
#   Subgraph 1: config-file
#   Subgraph 2: data-dir
```

**Status — resource apply duration (FJ-820)**

```bash
forjar status --state-dir state/ --resource-apply-duration
# Average apply duration per resource type:
#   Package — 2.50s
#   File — 0.15s
```

### Phase 70 — Advanced Governance & Analytics (FJ-821→FJ-828)

**Validate — dependency completeness check (FJ-821)**

```bash
forjar validate -f forjar.yaml --check-resource-dependencies-complete
# All dependency targets exist.
```

**Status — machine resource health (FJ-822)**

```bash
forjar status --state-dir state/ --machine-resource-health
# Machine resource health:
#   web-server — converged: 4, failed: 1, drifted: 0
```

**Graph — dependency chain per resource (FJ-823)**

```bash
forjar graph -f forjar.yaml --resource-dependency-chain web-server
# Dependency chain for web-server:
#   base-packages
#     system-config
```

**Apply — MS Teams webhook notifications (FJ-824)**

```bash
forjar apply -f forjar.yaml --notify-teams-webhook <WEBHOOK_URL>
```

**Validate — machine connectivity check (FJ-825)**

```bash
forjar validate -f forjar.yaml --check-machine-connectivity
# All machine addresses look valid.
```

**Status — fleet convergence trend (FJ-826)**

```bash
forjar status --state-dir state/ --fleet-convergence-trend
# Fleet convergence trend:
#   web-server — 80.0% converged
```

**Graph — bottleneck resources (FJ-827)**

```bash
forjar graph -f forjar.yaml --bottleneck-resources
# Bottleneck resources (high fan-in + fan-out):
#   base-packages — fan-in: 3, fan-out: 2
```

**Status — resource state distribution (FJ-828)**

```bash
forjar status --state-dir state/ --resource-state-distribution
# Resource state distribution:
#   CONVERGED — 12
#   FAILED — 2
#   DRIFTED — 1
```

### Phase 71 — Compliance & Observability (FJ-829→FJ-836)

**Validate — resource naming pattern (FJ-829)**

```bash
forjar validate -f forjar.yaml --check-resource-naming-pattern "app"
# Resources not matching pattern 'app' (1):
#   inference-server
```

**Status — machine apply count (FJ-830)**

```bash
forjar status --state-dir state/ --machine-apply-count
# Apply counts per machine:
#   web-01 — 5 resources tracked
#   db-01 — 3 resources tracked
```

**Graph — critical dependency path (FJ-831)**

```bash
forjar graph -f forjar.yaml --critical-dependency-path
# Critical dependency path (length 3):
#   top → mid → base
```

**Validate — resource provider support (FJ-833)**

```bash
forjar validate -f forjar.yaml --check-resource-provider-support
# All resource types are supported by their providers.
```

**Status — fleet apply history (FJ-834)**

```bash
forjar status --state-dir state/ --fleet-apply-history
# Fleet apply history (most recent):
#   web-01 / nginx-config — 2026-02-28T10:30:00Z
```

**Graph — resource depth histogram (FJ-835)**

```bash
forjar graph -f forjar.yaml --resource-depth-histogram
# Resource depth histogram:
#   depth 0 — 3 ###
#   depth 1 — 2 ##
#   depth 2 — 1 #
```

**Status — resource hash changes (FJ-836)**

```bash
forjar status --state-dir state/ --resource-hash-changes
# Resource hashes (5 tracked):
#   web-01 / nginx-config — abc123...
```

### Phase 72 — Security & Fleet Insights (FJ-837→FJ-844)

**Validate — secret references (FJ-837)**

```bash
forjar validate -f forjar.yaml --check-resource-secret-refs
# No secret reference issues found.
```

**Status — machine uptime estimate (FJ-838)**

```bash
forjar status --state-dir state/ --machine-uptime-estimate
# Machine uptime estimates (by tracked resources):
#   web-01 — 5 resources with apply history
```

**Graph — resource coupling score (FJ-839)**

```bash
forjar graph -f forjar.yaml --resource-coupling-score
# Resource coupling scores:
#   app <-> base — score 3
```

**Validate — idempotency hints (FJ-841)**

```bash
forjar validate -f forjar.yaml --check-resource-idempotency-hints
# All resources have idempotency characteristics.
```

**Status — fleet resource type breakdown (FJ-842)**

```bash
forjar status --state-dir state/ --fleet-resource-type-breakdown
# Fleet resource type breakdown:
#   Package — 8
#   File — 5
#   Service — 3
```

**Graph — resource change frequency (FJ-843)**

```bash
forjar graph -f forjar.yaml --resource-change-frequency
# Estimated change frequency (by dependency impact):
#   base — score 3
#   app — score 1
```

**Status — resource convergence time (FJ-844)**

```bash
forjar status --state-dir state/ --resource-convergence-time
# Average convergence time per resource:
#   nginx-config — 1.23s
```

### Phase 73 — Drift Intelligence & Governance (FJ-845→FJ-852)

**Validate — dependency depth limit (FJ-845)**

```bash
forjar validate -f forjar.yaml --check-resource-dependency-depth 3
# All dependency chains within limit (3).
```

**Status — machine drift age (FJ-846)**

```bash
forjar status --state-dir state/ --machine-drift-age
# Machine drift age (drifted resource count):
#   web1 — 2 drifted resources
```

**Graph — resource impact score (FJ-847)**

```bash
forjar graph -f forjar.yaml --resource-impact-score
# Resource impact scores (dependents + depth):
#   ssl-cert — score 4
#   base-packages — score 2
```

**Validate — machine affinity (FJ-849)**

```bash
forjar validate -f forjar.yaml --check-resource-machine-affinity
# All resources have valid machine affinity.
```

**Status — fleet failed resources (FJ-850)**

```bash
forjar status --state-dir state/ --fleet-failed-resources
# No failed resources across fleet.
```

**Graph — resource stability score (FJ-851)**

```bash
forjar graph -f forjar.yaml --resource-stability-score
# Resource stability scores (higher = more stable):
#   nginx-config — score 13
#   base-packages — score 10
```

**Status — resource dependency health (FJ-852)**

```bash
forjar status --state-dir state/ --resource-dependency-health
# Resource dependency health:
#   web1 / nginx — 5 converged deps
```

#### Phase 74 — Predictive Analysis & Fleet Governance

**Validate — check resource drift risk (FJ-853)**

```bash
forjar validate -f forjar.yaml --check-resource-drift-risk
# Resource drift risk scores:
#   nginx-config — risk 3 (file, 1 dependent)
#   base-packages — risk 1 (package, 0 dependents)
```

**Status — machine resource age distribution (FJ-854)**

```bash
forjar status --state-dir state/ --machine-resource-age-distribution
# Machine resource age distribution:
#   web1 — 3 resources, oldest 45d, newest 2d
```

**Graph — resource dependency fanout (FJ-855)**

```bash
forjar graph -f forjar.yaml --resource-dependency-fanout
# Resource dependency fan-out:
#   base-packages — fan-out 4
#   nginx-config — fan-out 1
```

**Apply — notify with custom headers (FJ-856)**

```bash
forjar apply -f forjar.yaml --state-dir state/ \
  --notify-custom-headers "https://hooks.example.com/forjar|Authorization:Bearer tok123|X-Source:forjar"
```

**Validate — check resource tag coverage (FJ-857)**

```bash
forjar validate -f forjar.yaml --check-resource-tag-coverage
# Tag coverage: 3/5 resources tagged (60%)
#   Missing tags: db-config, log-rotate
```

**Status — fleet convergence velocity (FJ-858)**

```bash
forjar status --state-dir state/ --fleet-convergence-velocity
# Fleet convergence velocity:
#   web1 — 100% converged
#   db1 — 80% converged
```

**Graph — resource dependency weight (FJ-859)**

```bash
forjar graph -f forjar.yaml --resource-dependency-weight
# Resource dependency weights:
#   base-packages → nginx-config — weight 2
#   nginx-config → nginx-service — weight 1
```

**Status — resource failure correlation (FJ-860)**

```bash
forjar status --state-dir state/ --resource-failure-correlation
# Resource failure correlation:
#   nginx (Package) — failed on 2 machines: web1, web2
```

#### Phase 75 — Resource Lifecycle & Operational Intelligence

**Validate — check resource lifecycle hooks (FJ-861)**

```bash
forjar validate -f forjar.yaml --check-resource-lifecycle-hooks
# All lifecycle hook references are valid.
```

**Status — machine resource churn rate (FJ-862)**

```bash
forjar status --state-dir state/ --machine-resource-churn-rate
# Machine resource churn rate:
#   web1 — 5 resources tracked
#   db1 — 3 resources tracked
```

**Graph — resource dependency bottleneck (FJ-863)**

```bash
forjar graph -f forjar.yaml --resource-dependency-bottleneck
# Dependency bottlenecks (fan-in + fan-out):
#   base-packages — fan-in 0, fan-out 3, total 3
#   nginx-config — fan-in 1, fan-out 2, total 3
```

**Apply — notify with custom JSON (FJ-864)**

```bash
forjar apply -f forjar.yaml --state-dir state/ \
  --notify-custom-json "https://hooks.example.com|{\"status\":\"{{status}}\",\"config\":\"{{config}}\"}"
```

**Validate — check resource provider version (FJ-865)**

```bash
forjar validate -f forjar.yaml --check-resource-provider-version
# All provider versions are compatible.
```

**Status — fleet resource staleness (FJ-866)**

```bash
forjar status --state-dir state/ --fleet-resource-staleness
# Fleet resource staleness (oldest first):
#   web1 / nginx — last applied 2025-01-15T10:30:00Z
#   db1 / postgres — last applied 2025-02-01T14:00:00Z
```

**Graph — resource type clustering (FJ-867)**

```bash
forjar graph -f forjar.yaml --resource-type-clustering
# Resource type clusters:
#   Package — 3 resources: nginx, curl, base-packages
#   File — 2 resources: nginx-config, app-config
#   Service — 1 resource: nginx-service
```

**Status — machine convergence trend (FJ-868)**

```bash
forjar status --state-dir state/ --machine-convergence-trend
# Machine convergence trend:
#   web1 — 5/5 converged (100.0%)
#   db1 — 2/3 converged (66.7%)
```

#### Phase 76 — Capacity Planning & Configuration Analytics

**Validate — check resource naming convention (FJ-869)**

```bash
forjar validate -f forjar.yaml --check-resource-naming-convention
# All resources follow naming conventions.
```

**Status — machine capacity utilization (FJ-870)**

```bash
forjar status --state-dir state/ --machine-capacity-utilization
# Machine capacity utilization:
#   web1 — 5 resources
#   db1 — 3 resources
```

**Graph — resource dependency cycle risk (FJ-871)**

```bash
forjar graph -f forjar.yaml --resource-dependency-cycle-risk
# Dependency cycle risks:
#   app ↔ config — mutual depth 1
```

**Apply — notify with custom filter (FJ-872)**

```bash
forjar apply -f forjar.yaml --state-dir state/ \
  --notify-custom-filter "https://hooks.example.com|type:Package,status:Failed"
```

**Validate — check resource idempotency (FJ-873)**

```bash
forjar validate -f forjar.yaml --check-resource-idempotency
# All resources appear idempotent-safe.
```

**Status — fleet configuration entropy (FJ-874)**

```bash
forjar status --state-dir state/ --fleet-configuration-entropy
# Fleet configuration entropy (8 total resources):
#   Package — 4 (50.0%)
#   File — 3 (37.5%)
#   Service — 1 (12.5%)
```

**Graph — resource impact radius (FJ-875)**

```bash
forjar graph -f forjar.yaml --resource-impact-radius
# Resource impact radius (blast radius):
#   base-packages — impact radius 3
#   nginx-config — impact radius 1
#   nginx-service — impact radius 0
```

**Status — machine resource freshness (FJ-876)**

```bash
forjar status --state-dir state/ --machine-resource-freshness
# Machine resource freshness (oldest first):
#   web1 / nginx-config — last applied 2025-01-15T10:30:00Z
#   web1 / nginx — last applied 2025-02-01T14:00:00Z
```

#### Phase 77 — Operational Maturity & Compliance Automation

**Validate — check resource documentation (FJ-877)**

```bash
forjar validate -f forjar.yaml --check-resource-documentation
# Resources missing documentation:
#   data-dir
#   dev-tools
```

**Status — machine error budget (FJ-878)**

```bash
forjar status --state-dir state/ --machine-error-budget
# Machine error budget (failed / total):
#   web1 — 1/5 failed (20.0% error budget consumed)
```

**Graph — resource dependency health map (FJ-879)**

```bash
forjar graph -f forjar.yaml --resource-dependency-health-map
# Dependency health map:
#   base (no dependencies)
#   app → base
```

**Validate — check resource ownership (FJ-881)**

```bash
forjar validate -f forjar.yaml --check-resource-ownership
# Resources missing ownership (no tags or resource_group):
#   data-dir
#   dev-tools
```

**Status — fleet compliance score (FJ-882)**

```bash
forjar status --state-dir state/ --fleet-compliance-score
# Fleet compliance score: 80.0% (4/5 resources converged)
```

**Graph — resource change propagation (FJ-883)**

```bash
forjar graph -f forjar.yaml --resource-change-propagation
# Change propagation analysis (resources by impact depth):
#   base — propagation depth 2
#   middleware — propagation depth 1
```

**Status — machine mean time to recovery (FJ-884)**

```bash
forjar status --state-dir state/ --machine-mean-time-to-recovery
# Machine mean time to recovery:
#   web1 — event data present
```

#### Phase 78 — Automation Intelligence & Fleet Optimization

**Validate — check resource secret exposure (FJ-885)**

```bash
forjar validate -f examples/dogfood-packages.yaml --check-resource-secret-exposure
# No secret exposures detected.

forjar validate -f examples/dogfood-packages.yaml --check-resource-secret-exposure --json
# {"secret_exposures":[]}
```

**Status — machine resource dependency health (FJ-886)**

```bash
forjar status --state-dir state/ --machine-resource-dependency-health
# Machine resource dependency health:
#   web1 — 3/4 healthy
```

**Graph — resource dependency depth analysis (FJ-887)**

```bash
forjar graph -f examples/dogfood-packages.yaml --resource-dependency-depth-analysis
# Dependency depth analysis (deepest first):
#   tool-config — depth 1
#   data-dir — depth 0
#   dev-tools — depth 0
```

**Validate — check resource tag standards (FJ-889)**

```bash
forjar validate -f examples/dogfood-packages.yaml --check-resource-tag-standards
# All resource tags follow naming standards.
```

**Status — fleet resource type health (FJ-890)**

```bash
forjar status --state-dir state/ --fleet-resource-type-health
# Fleet resource type health:
#   File — 2/3 converged
#   Package — 5/5 converged
```

**Graph — resource dependency fan analysis (FJ-891)**

```bash
forjar graph -f examples/dogfood-packages.yaml --resource-dependency-fan-analysis
# Fan-in/fan-out analysis:
#   dev-tools — fan-in: 1, fan-out: 0
#   tool-config — fan-in: 0, fan-out: 1
#   data-dir — fan-in: 0, fan-out: 0
```

**Status — machine resource convergence rate (FJ-892)**

```bash
forjar status --state-dir state/ --machine-resource-convergence-rate
# Machine resource convergence rate:
#   web1 — 3/4 converged (75.0%)
```

#### Phase 79 — Security Hardening & Operational Insights

**Validate — check resource privilege escalation (FJ-893)**

```bash
forjar validate -f examples/dogfood-packages.yaml --check-resource-privilege-escalation
# No privilege escalation risks detected.
```

**Status — machine resource failure correlation (FJ-894)**

```bash
forjar status --state-dir state/ --machine-resource-failure-correlation
# Resource failure correlations:
#   nginx — failed on: web1, web2
```

**Graph — resource dependency isolation score (FJ-895)**

```bash
forjar graph -f examples/dogfood-packages.yaml --resource-dependency-isolation-score
# Dependency isolation scores (1.0 = fully isolated):
#   data-dir — 1.00
#   dev-tools — 0.50
#   tool-config — 0.50
```

**Validate — check resource update safety (FJ-897)**

```bash
forjar validate -f examples/dogfood-packages.yaml --check-resource-update-safety
# All resources can be safely updated.
```

**Status — fleet resource age distribution (FJ-898)**

```bash
forjar status --state-dir state/ --fleet-resource-age-distribution
# Fleet resource age distribution:
#   has_applied_at — 5 resources
#   no_applied_at — 2 resources
```

**Graph — resource dependency stability score (FJ-899)**

```bash
forjar graph -f examples/dogfood-packages.yaml --resource-dependency-stability-score
# Dependency stability scores (1.0 = most stable):
#   data-dir — 1.00
#   dev-tools — 1.00
#   tool-config — 0.50
```

**Status — machine resource rollback readiness (FJ-900)**

```bash
forjar status --state-dir state/ --machine-resource-rollback-readiness
# Machine rollback readiness:
#   web1 — partial (lock only, no snapshots)
```

#### Phase 80 — Operational Resilience & Configuration Intelligence

**Validate — check resource cross-machine consistency (FJ-901)**

```bash
forjar validate -f examples/dogfood-packages.yaml --check-resource-cross-machine-consistency
# No cross-machine inconsistencies found.
```

**Status — machine resource health trend (FJ-902)**

```bash
forjar status --state-dir state/ --machine-resource-health-trend
# Machine resource health trends:
#   web1 — current data only (no historical trend)
```

**Graph — resource dependency critical path length (FJ-903)**

```bash
forjar graph -f examples/dogfood-packages.yaml --resource-dependency-critical-path-length
# Critical path lengths (longest chain to root):
#   tool-config — 2
#   data-dir — 1
#   dev-tools — 1
```

**Validate — check resource version pinning (FJ-905)**

```bash
forjar validate -f examples/dogfood-packages.yaml --check-resource-version-pinning
# Resources without pinned versions:
#   dev-tools
```

**Status — fleet resource drift velocity (FJ-906)**

```bash
forjar status --state-dir state/ --fleet-resource-drift-velocity
# Fleet resource drift velocity:
#   web1 — 1/4 drifted (25.0%)
```

**Graph — resource dependency redundancy score (FJ-907)**

```bash
forjar graph -f examples/dogfood-packages.yaml --resource-dependency-redundancy-score
# Redundancy scores (higher = more redundant paths):
#   data-dir — 0.00
#   dev-tools — 0.00
#   tool-config — 0.00
```

**Status — machine resource apply success trend (FJ-908)**

```bash
forjar status --state-dir state/ --machine-resource-apply-success-trend
# Machine apply success trends:
#   web1 — event history available
```

#### Phase 81 — Predictive Analytics & Configuration Quality

**Validate — check resource dependency completeness (FJ-909)**

```bash
forjar validate -f examples/dogfood-packages.yaml --check-resource-dependency-completeness
# All dependency references are complete.
```

**Status — machine resource MTTR estimate (FJ-910)**

```bash
forjar status --state-dir state/ --machine-resource-mttr-estimate
# Machine MTTR estimates:
#   intel — no data
```

**Graph — resource dependency centrality score (FJ-911)**

```bash
forjar graph -f examples/dogfood-packages.yaml --resource-dependency-centrality-score
# Betweenness centrality scores:
#   data-dir — 0.000
#   dev-tools — 0.000
#   tool-config — 0.000
```

**Validate — check resource state coverage (FJ-913)**

```bash
forjar validate -f examples/dogfood-packages.yaml --check-resource-state-coverage
# Resources without explicit state:
#   dev-tools
#   tool-config
```

**Status — fleet resource convergence forecast (FJ-914)**

```bash
forjar status --state-dir state/ --fleet-resource-convergence-forecast
# No convergence forecast data available.
```

**Graph — resource dependency bridge detection (FJ-915)**

```bash
forjar graph -f examples/dogfood-packages.yaml --resource-dependency-bridge-detection
# Bridge edges (1):
#   tool-config → dev-tools
```

**Status — machine resource error budget forecast (FJ-916)**

```bash
forjar status --state-dir state/ --machine-resource-error-budget-forecast
# No error budget forecast data available.
```

**Validate — check resource rollback safety (FJ-917)**

```bash
forjar validate -f examples/dogfood-triggers.yaml --check-resource-rollback-safety
# Resources with rollback safety concerns:
#   app-service — triggers 1 other resources
#   monitoring — triggers 2 other resources
```

**Status — machine resource dependency lag (FJ-918)**

```bash
forjar status --state-dir state/ --machine-resource-dependency-lag
# No dependency lag data available.
```

**Graph — resource dependency cluster coefficient (FJ-919)**

```bash
forjar graph -f examples/dogfood-triggers.yaml --resource-dependency-cluster-coefficient
# Clustering coefficients:
#   app-config — 0.000
#   app-service — 0.000
#   monitoring — 0.000
```

**Validate — check resource config maturity (FJ-921)**

```bash
forjar validate -f examples/dogfood-tags.yaml --check-resource-config-maturity
# Resource configuration maturity scores:
#   db-config — 1/5
#   web-config — 1/5
```

**Status — fleet resource dependency lag (FJ-922)**

```bash
forjar status --state-dir state/ --fleet-resource-dependency-lag
# Fleet dependency lag: 0/0 resources converged (0.0% lagging)
```

**Graph — resource dependency modularity score (FJ-923)**

```bash
forjar graph -f examples/dogfood-triggers.yaml --resource-dependency-modularity-score
# Modularity score: 0.500
#   Community 0 — app-config, app-service, monitoring
```

**Status — machine resource config drift rate (FJ-924)**

```bash
forjar status --state-dir state/ --machine-resource-config-drift-rate
# No configuration drift rate data available.
```

#### Phase 83 — Advanced Graph Analytics & Fleet Observability (FJ-925→FJ-932)

```bash
forjar validate -f forjar.yaml --check-resource-dependency-ordering
# All resource dependencies are topologically valid.
```

```bash
forjar validate -f forjar.yaml --check-resource-tag-completeness
# Resources missing tags:
#   nginx-pkg
```

```bash
forjar status --state-dir state/ --machine-resource-convergence-lag
# No convergence lag data available.
```

```bash
forjar status --state-dir state/ --fleet-resource-convergence-lag
# Fleet convergence lag: 0 resources lagging
```

```bash
forjar status --state-dir state/ --machine-resource-dependency-depth
# No dependency depth data available.
```

```bash
forjar graph -f forjar.yaml --resource-dependency-diameter
# Graph diameter: 1
```

```bash
forjar graph -f forjar.yaml --resource-dependency-eccentricity
# Resource eccentricity:
#   app — eccentricity 1
#   base — eccentricity 0
```

#### Phase 84 — Compliance Analytics & Infrastructure Forecasting (FJ-933→FJ-940)

```bash
# FJ-933: Check resource naming standards (no spaces, lowercase start, no double underscores)
forjar validate -f forjar.yaml --check-resource-naming-standards
# All resource names follow naming conventions.

# FJ-934: Convergence velocity per machine (converged/total ratio)
forjar status --state-dir state --machine-resource-convergence-velocity
# Convergence velocity:
#   web — 0.8750
#   db — 1.0000

# FJ-935: Dependency graph edge density
forjar graph -f forjar.yaml --resource-dependency-density
# Graph density: 0.1667 (4 nodes, 1 edges)

# FJ-936: Route notifications by resource type
forjar apply -f forjar.yaml --notify-custom-routing "file:slack|package:email|service:pagerduty"

# FJ-937: Detect asymmetric dependency declarations
forjar validate -f forjar.yaml --check-resource-dependency-symmetry
# No asymmetric dependencies detected.

# FJ-938: Fleet-wide convergence velocity
forjar status --state-dir state --fleet-resource-convergence-velocity
# Fleet convergence velocity: 0.9375 (2 machines)

# FJ-939: Transitive reduction ratio in dependency graph
forjar graph -f forjar.yaml --resource-dependency-transitivity
# Transitivity: 0/3 edges redundant (ratio: 0.0000)

# FJ-940: Failure recurrence per machine
forjar status --state-dir state --machine-resource-failure-recurrence
# Failure recurrence:
#   web — 2 failed resources
```

#### Phase 85 — Advanced Compliance & Dependency Intelligence (FJ-941→FJ-948)

```bash
# FJ-941: Detect circular alias references
forjar validate -f forjar.yaml --check-resource-circular-alias
# No circular alias references detected.

# FJ-942: Drift frequency per machine
forjar status --state-dir state --machine-resource-drift-frequency
# Drift frequency:
#   web — 3 drifted resources

# FJ-943: Fan-out analysis (outgoing dependency edges)
forjar graph -f forjar.yaml --resource-dependency-fan-out
# Fan-out analysis (max: 3):
#   app — 3 outgoing
#   base — 0 outgoing

# FJ-944: Deduplicate notifications within a time window
forjar apply -f forjar.yaml --notify-custom-dedup-window "https://hooks.example.com|60"

# FJ-945: Warn when dependency depth exceeds threshold
forjar validate -f forjar.yaml --check-resource-dependency-depth-limit
# All dependency chains within depth limit (5).

# FJ-946: Fleet-wide drift frequency
forjar status --state-dir state --fleet-resource-drift-frequency
# Fleet drift frequency: 5 drifted resources across 2 machines

# FJ-947: Fan-in analysis (incoming dependency edges)
forjar graph -f forjar.yaml --resource-dependency-fan-in
# Fan-in analysis (max: 2):
#   base — 2 incoming
#   app — 0 incoming

# FJ-948: Apply duration trend per machine
forjar status --state-dir state --machine-resource-apply-duration-trend
# Apply duration trends:
#   web — avg 1.3000s
#   db — avg 0.8500s
```

#### Phase 86 — Resource Lifecycle & Configuration Maturity (FJ-949→FJ-956)

```bash
# FJ-949: Detect unused parameters
forjar validate -f forjar.yaml --check-resource-unused-params
# Unused parameters:
#   base_dir

# FJ-950: Convergence streak per machine
forjar status --state-dir state --machine-resource-convergence-streak
# Convergence streaks:
#   web — 2 consecutive converged

# FJ-951: Dependency path count
forjar graph -f forjar.yaml --resource-dependency-path-count
# Total dependency paths: 1 (2 nodes)

# FJ-952: Rate-limit notifications per channel
forjar apply -f forjar.yaml --notify-custom-rate-limit "https://hooks.example.com|10/min"

# FJ-953: Machine resource balance check
forjar validate -f forjar.yaml --check-resource-machine-balance
# Resource distribution is balanced (ratio: 0.0000).

# FJ-954: Fleet-wide convergence streak
forjar status --state-dir state --fleet-resource-convergence-streak
# Fleet convergence streak avg: 2.0000 (1 machines)

# FJ-955: Articulation points in dependency graph
forjar graph -f forjar.yaml --resource-dependency-articulation-points
# No articulation points found.

# FJ-956: Error distribution per machine
forjar status --state-dir state --machine-resource-error-distribution
# Error distribution:
#   web — 1 failed, 1 drifted
```

#### Phase 87 — Configuration Drift Analytics & Dependency Health (FJ-957→FJ-964)

```bash
# FJ-957: Content hash consistency check
forjar validate -f forjar.yaml --check-resource-content-hash-consistency
# All content hashes are consistent.

# FJ-958: Drift age per machine resource
forjar status --state-dir state --machine-resource-drift-age
# Drift ages:
#   web/config — 2.00h drifted

# FJ-959: Longest dependency path (critical chain)
forjar graph -f forjar.yaml --resource-dependency-longest-path
# Longest dependency path (2 hops):
#   c → b → a

# FJ-960: Exponential backoff for notification retries
forjar apply -f forjar.yaml --notify-custom-backoff "https://hooks.example.com|exponential"

# FJ-961: Dependency reference completeness
forjar validate -f forjar.yaml --check-resource-dependency-refs
# All dependency references are valid.

# FJ-962: Fleet-wide drift age aggregation
forjar status --state-dir state --fleet-resource-drift-age
# Fleet drift age: avg 2.00h across 1 drifted resources

# FJ-963: Strongly connected components
forjar graph -f forjar.yaml --resource-dependency-strongly-connected
# No strongly connected components found (DAG is acyclic).

# FJ-964: Recovery rate per machine
forjar status --state-dir state --machine-resource-recovery-rate
# Recovery rates:
#   web — 50.0% recovered
```

#### Phase 88 — Drift Velocity, Trigger Refs & Topological Depth (FJ-965→FJ-972)

```bash
# FJ-965: Validate trigger references
forjar validate -f forjar.yaml --check-resource-trigger-refs
# All trigger references are valid.

# FJ-966: Drift velocity per machine
forjar status --state-dir state --machine-resource-drift-velocity
# Drift velocities:
#   web — 0.50 drifts/hour

# FJ-967: Topological depth of each resource
forjar graph -f forjar.yaml --resource-dependency-topological-depth
# Topological depth (max: 4):
#   monitor — depth 4
#   app — depth 3

# FJ-968: Circuit breaker for notification failures
forjar apply -f forjar.yaml --notify-custom-circuit-breaker "https://hooks.example.com|5"

# FJ-969: Parameter type safety validation
forjar validate -f forjar.yaml --check-resource-param-type-safety
# All parameter types look consistent.

# FJ-970: Fleet-wide recovery rate
forjar status --state-dir state --fleet-resource-recovery-rate
# Fleet recovery rate: 75.0% across 2 machines

# FJ-971: Weak dependency links (cascading failure risk)
forjar graph -f forjar.yaml --resource-dependency-weak-links
# Weak links (shared dependencies, cascading risk):
#   config → base_dir (2 dependents)

# FJ-972: Convergence efficiency per machine
forjar status --state-dir state --machine-resource-convergence-efficiency
# Convergence efficiency:
#   web — 80.0% (4 converged / 5 total)
```

#### Phase 89 — Dependency Visualization & Fleet Health Scoring (FJ-973→FJ-980)

```bash
# FJ-973: Environment variable consistency check
forjar validate -f forjar.yaml --check-resource-env-consistency
# All environment variable references are consistent.

# FJ-974: Apply frequency per machine
forjar status --state-dir state --machine-resource-apply-frequency
# Apply frequencies:
#   web — 6 resources applied

# FJ-975: Minimum edge cut (bridge detection)
forjar graph -f forjar.yaml --resource-dependency-minimum-cut
# Minimum cut edges (bridges):
#   app → migrations

# FJ-976: Dead-letter queue for failed notifications
forjar apply -f forjar.yaml --notify-custom-dead-letter "https://hooks.example.com|my-dlq"

# FJ-977: Secret rotation policy validation
forjar validate -f forjar.yaml --check-resource-secret-rotation
# All secret resources have rotation metadata.

# FJ-978: Composite fleet health score
forjar status --state-dir state --fleet-resource-health-score
# Fleet health score: 83% (5 converged, 1 drifted, 0 failed of 6 total)

# FJ-979: Dominator tree (single points of failure)
forjar graph -f forjar.yaml --resource-dependency-dominator-tree
# Dominator tree (single points of failure):
#   base_dir — dominates 5 resources

# FJ-980: Machine staleness index
forjar status --state-dir state --machine-resource-staleness-index
# Staleness index (higher = more stale):
#   web — 0.6042
```

#### Phase 90 — Resource Lifecycle & Dependency Resilience (FJ-981→FJ-988)

```bash
# FJ-981: Resource lifecycle completeness check
forjar validate -f forjar.yaml --check-resource-lifecycle-completeness
# All resources have complete lifecycle definitions.

# FJ-982: Drift recurrence per machine
forjar status --state-dir state --machine-resource-drift-recurrence
# Drift recurrence:
#   web — 3 resources drifted

# FJ-983: Edge resilience scores (0=bridge, 1=resilient)
forjar graph -f forjar.yaml --resource-dependency-resilience-score
# Edge resilience scores (0=bridge, 1=resilient):
#   app → migrations — 0.00
#   config → base_dir — 1.00

# FJ-984: Custom escalation notifications
forjar apply -f forjar.yaml --notify-custom-escalation "https://hooks.example.com|warning"

# FJ-985: Resource-provider compatibility check
forjar validate -f forjar.yaml --check-resource-provider-compatibility
# All resource types are compatible with providers.

# FJ-986: Fleet drift heatmap
forjar status --state-dir state --fleet-resource-drift-heatmap
# Drift heatmap:
#   web    2/6  ( 33.3%)
#   db     0/4  (  0.0%)

# FJ-987: PageRank importance ranking
forjar graph -f forjar.yaml --resource-dependency-pagerank
# PageRank importance scores:
#   base_dir — 0.321761
#   migrations — 0.181574

# FJ-988: Convergence trend (p90)
forjar status --state-dir state --machine-resource-convergence-trend-p90
# Convergence trend:
#   web — 80.0% converged (5 resources)
```

#### Phase 91 — Advanced Governance & Operational Depth (FJ-989→FJ-996)

```bash
# FJ-989: Enforce naming conventions on resource names
forjar validate -f forjar.yaml --check-resource-naming-convention-strict
# All resource names follow naming conventions.

# FJ-990: Drift age in hours per resource
forjar status --state-dir state --machine-resource-drift-age-hours
# Drift age (hours):
#   web/config — 2.00h

# FJ-991: Betweenness centrality for each resource
forjar graph -f forjar.yaml --resource-dependency-betweenness-centrality
# Betweenness centrality:
#   base_dir — 8.0000
#   config — 3.0000

# FJ-992: Correlate notifications by time window
forjar apply -f forjar.yaml --notify-custom-correlation "https://hooks.example.com|30s"

# FJ-993: Idempotency annotation check
forjar validate -f forjar.yaml --check-resource-idempotency-annotations
# Resources without idempotency annotations: 6

# FJ-994: Convergence percentiles (p50, p90, p99)
forjar status --state-dir state --fleet-resource-convergence-percentile
# Convergence percentiles (3 machines):
#   p50 — 85.0%
#   p90 — 100.0%
#   p99 — 100.0%

# FJ-995: Transitive closure size per resource
forjar graph -f forjar.yaml --resource-dependency-closure-size
# Transitive closure sizes:
#   healthcheck — 5 reachable
#   app — 4 reachable

# FJ-996: Error rate per machine
forjar status --state-dir state --machine-resource-error-rate
# Error rates:
#   web — 0.0% (0/6 failed)
```

#### Phase 92 — Fleet Observability & Dependency Topology (FJ-997→FJ-1004)

```bash
# FJ-997: Resource content size limit check
forjar validate -f forjar.yaml --check-resource-content-size-limit
# All resource content within size limits (10240 bytes).

# FJ-998: Convergence gap per machine
forjar status --state-dir state --machine-resource-convergence-gap
# Convergence gap (0=fully converged):
#   web — 20.0% gap (5 resources)

# FJ-999: Eccentricity map (max distance from each node)
forjar graph -f forjar.yaml --resource-dependency-eccentricity-map
# Eccentricity map:
#   healthcheck — 4
#   app — 3

# FJ-1000: Sample notifications at configurable rate
forjar apply -f forjar.yaml --notify-custom-sampling "https://hooks.example.com|10"

# FJ-1001: Fan-in/fan-out limit check
forjar validate -f forjar.yaml --check-resource-dependency-fan-limit
# All resources within fan-in/fan-out limit (10).

# FJ-1002: Error distribution across fleet
forjar status --state-dir state --fleet-resource-error-distribution
# Error distribution:
#   web    1/6
#   db     0/4

# FJ-1003: Diameter path (longest shortest path)
forjar graph -f forjar.yaml --resource-dependency-diameter-path
# Graph diameter: 4 (path: healthcheck → app → migrations → config → base_dir)

# FJ-1004: Convergence stability score
forjar status --state-dir state --machine-resource-convergence-stability
# Convergence stability: 87.5% (mean: 90.0%, 3 machines)
```

#### Phase 95 — Operational Resilience & Runtime Diagnostics (FJ-1021→FJ-1028)

```bash
# FJ-1021: Fleet apply success rate trend
forjar status --state-dir state --fleet-apply-success-rate-trend
# web: 66.7% (2/3)
# db: 100.0% (4/4)

# FJ-1022: Lifecycle hook coverage check
forjar validate -f forjar.yaml --check-resource-lifecycle-hook-coverage
# warning: nginx-svc (service) has no lifecycle hooks
# warning: vim-pkg (package) has no lifecycle hooks

# FJ-1023: Parallel execution groups
forjar graph -f forjar.yaml --resource-dependency-parallel-groups
# Group 0 (parallel): base_dir, config
# Group 1 (parallel): app, migrations
# Group 2 (parallel): healthcheck

# FJ-1024: Drift flapping detection
forjar status --state-dir state --machine-resource-drift-flapping
# config: drifted (file)
# nginx: drifted (service)

# FJ-1025: Secret rotation age check
forjar validate -f forjar.yaml --check-resource-secret-rotation-age
# review: db_password contains encrypted secret (rotation recommended)

# FJ-1026: Execution cost estimation
forjar graph -f forjar.yaml --resource-dependency-execution-cost
# Total resources: 5
# Total estimated cost: 12
# Critical path cost: 9 (path: base_dir → app → healthcheck)

# FJ-1027: Drift type heatmap
forjar status --state-dir state --fleet-resource-type-drift-heatmap
# file: 3 drifted across 2 machines
# service: 1 drifted across 1 machines

# FJ-1028: Dependency chain depth check
forjar validate -f forjar.yaml --check-resource-dependency-chain-depth
# All dependency chains within depth limit (10).
```

#### Phase 96 — Transport Diagnostics & Recipe Governance (FJ-1029→FJ-1036)

```bash
# FJ-1029: SSH connection health per machine
forjar status --state-dir ./state --machine-ssh-connection-health
# === Machine SSH Connection Health ===
#   ✓ web: transport=local, healthy=true

# FJ-1030: Recipe input completeness check
forjar validate -f forjar.yaml --check-recipe-input-completeness
# No missing recipe input references found.

# FJ-1031: Recipe expansion map
forjar graph -f forjar.yaml --resource-recipe-expansion-map
# Resources grouped by type (no recipe origin):
#   file -> config, readme
#   package -> vim, curl

# FJ-1032: Lock file staleness report
forjar status --state-dir ./state --lock-file-staleness-report
# === Lock File Staleness Report ===
#   web: generated=2026-02-28T00:00:00Z, resources=3, size=512B

# FJ-1033: Cross-machine content duplicates
forjar validate -f forjar.yaml --check-resource-cross-machine-content-duplicates
# No cross-machine content duplicates found.

# FJ-1034: Critical chain path analysis
forjar graph -f forjar.yaml --resource-dependency-critical-chain-path
# Critical chain path (3 nodes):
#   repo -> build -> deploy

# FJ-1035: Fleet transport method summary
forjar status --state-dir ./state --fleet-transport-method-summary
# === Fleet Transport Method Summary ===
#   Local: 1 machines ["web"]
#   SSH:   2 machines ["db", "cache"]

# FJ-1036: Machine reference validity
forjar validate -f forjar.yaml --check-resource-machine-reference-validity
# No machine reference violations found.
```

#### Phase 97 — State Analytics & Capacity Planning (FJ-1037→FJ-1044)

```bash
# FJ-1037: Fleet state churn analysis
forjar status --state-dir ./state --fleet-state-churn-analysis
# === Fleet State Churn Analysis ===
#   web: resources=5, drifted=0, churn=stable

# FJ-1038: Resource health correlation
forjar validate -f forjar.yaml --check-resource-health-correlation
# Dependency hub: base-config (depended on by 4 resources)

# FJ-1039: Apply order simulation
forjar graph -f forjar.yaml --resource-apply-order-simulation
# Level 1 (parallel): base-pkg, base-config
# Level 2 (parallel): app-config
# Level 3 (parallel): app-service

# FJ-1040: Config maturity score
forjar status --state-dir ./state --config-maturity-score
# === Config Maturity Score ===
#   web: score=80/100, grade=B

# FJ-1041: Dependency optimization
forjar validate -f forjar.yaml --check-dependency-optimization
# Redundant edge: svc -> base (already reachable via svc -> cfg -> base)

# FJ-1042: Resource provenance summary
forjar graph -f forjar.yaml --resource-provenance-summary
# (file, web): 3 resources, avg depth 1.3
# (package, web): 2 resources, avg depth 0.0

# FJ-1043: Fleet capacity utilization
forjar status --state-dir ./state --fleet-capacity-utilization
# === Fleet Capacity Utilization ===
#   Machines: 3, Resources: 15, Avg: 5.0/machine

# FJ-1044: Resource consolidation opportunities
forjar validate -f forjar.yaml --check-resource-consolidation-opportunities
# No consolidation opportunities found.
```

#### Phase 98 — Compliance Automation & Drift Intelligence (FJ-1045→FJ-1052)

```bash
# FJ-1045: Fleet drift velocity trend
forjar status --state-dir ./state --fleet-drift-velocity-trend
# === Fleet Drift Velocity Trend ===
#   web: drifted=1/5, velocity=low

# FJ-1046: Resource compliance tags
forjar validate -f forjar.yaml --check-resource-compliance-tags
# Resources missing compliance tags (2):
#   warning: app-config has no tags matching compliance keywords

# FJ-1047: Resource dependency risk score
forjar graph -f forjar.yaml --resource-dependency-risk-score
# Risk scores:
#   base-pkg: risk=0.82 (high fan-in, infra layer)
#   app-service: risk=0.35 (leaf, app layer)

# FJ-1048: Machine convergence window
forjar status --state-dir ./state --machine-convergence-window
# === Machine Convergence Window ===
#   web: converged=4/5, window=80%

# FJ-1049: Resource rollback coverage
forjar validate -f forjar.yaml --check-resource-rollback-coverage
# Resources lacking rollback coverage (1):
#   warning: app-service — no pre_apply or post_apply hook defined

# FJ-1050: Resource dependency layering
forjar graph -f forjar.yaml --resource-dependency-layering
# Layers:
#   infra: base-pkg (1)
#   config: app-config (1)
#   app: app-service (1)

# FJ-1051: Fleet resource age histogram
forjar status --state-dir ./state --fleet-resource-age-histogram
# === Resource Age Histogram ===
#   <1h: 2, 1-24h: 3, 1-7d: 0, >7d: 0

# FJ-1052: Resource dependency balance
forjar validate -f forjar.yaml --check-resource-dependency-balance
# Dependency balance: max fan-in=3 (base-pkg), mean=1.2
```

#### Phase 99 — Security Posture & Resource Lifecycle (FJ-1053→FJ-1060)

```bash
# FJ-1053: Fleet security posture summary
forjar status --state-dir ./state --fleet-security-posture-summary
# === Fleet Security Posture ===
#   web: secret_refs=2, privileged=1, tls=1, posture=moderate

# FJ-1054: Resource secret scope
forjar validate -f forjar.yaml --check-resource-secret-scope
# Secret scope warnings: db-creds deploys to 2 machines

# FJ-1055: Resource lifecycle stage map
forjar graph -f forjar.yaml --resource-lifecycle-stage-map
# Lifecycle stages:
#   active: app-config, app-service
#   stable: base-pkg
#   deprecated: legacy-cron

# FJ-1056: Machine resource freshness index
forjar status --state-dir ./state --machine-resource-freshness-index
# === Machine Resource Freshness Index ===
#   web: freshness=95/100, generated_at=2026-02-28T00:00:00Z

# FJ-1057: Resource deprecation usage
forjar validate -f forjar.yaml --check-resource-deprecation-usage
# warning: new-svc depends on deprecated resource old-config

# FJ-1058: Resource dependency age overlay
forjar graph -f forjar.yaml --resource-dependency-age-overlay
# Dependency age overlay (3 edges):
#   cfg (file) -> pkg (package)
#   svc (service) -> cfg (file)

# FJ-1059: Fleet resource type coverage
forjar status --state-dir ./state --fleet-resource-type-coverage
# === Fleet Resource Type Coverage ===
#   file | 3 machine(s): db, web, worker
#   package | 2 machine(s): db, web

# FJ-1060: Resource when condition coverage
forjar validate -f forjar.yaml --check-resource-when-condition-coverage
# warning: b depends on conditional a but has no when clause
```

#### Phase 100 — Operational Intelligence & Graph Health (FJ-1061→FJ-1068)

```bash
# FJ-1061: Fleet apply cadence
forjar status --state-dir ./state --fleet-apply-cadence
# === Fleet Apply Cadence ===
#   web: last_apply=2026-02-28T00:00:00Z, cadence=daily

# FJ-1062: Resource dependency symmetry (deep)
forjar validate -f forjar.yaml --check-resource-dependency-symmetry-deep
# Dependency symmetry (deep): ok (0 asymmetric pairs)

# FJ-1063: Resource dependency health overlay
forjar graph -f forjar.yaml --resource-dependency-health-overlay
# Dependency health overlay:
#   pkg (package) [healthy] -> cfg (file) [healthy]

# FJ-1064: Machine resource error classification
forjar status --state-dir ./state --machine-resource-error-classification
# === Machine Resource Error Classification ===
#   web: converged=1, drifted=1, failed=0

# FJ-1065: Resource tag namespace
forjar validate -f forjar.yaml --check-resource-tag-namespace
# Tag namespace analysis: 1 namespaced, 1 unnamespaced

# FJ-1066: Resource dependency width analysis
forjar graph -f forjar.yaml --resource-dependency-width-analysis
# Dependency width analysis:
#   level 0: 2 nodes (a, b)
#   level 1: 1 nodes (c)
#   max_width=2

# FJ-1067: Fleet resource convergence summary
forjar status --state-dir ./state --fleet-resource-convergence-summary
# === Fleet Resource Convergence Summary ===
#   web: converged=1, drifted=1, total=2, pct=50.0%

# FJ-1068: Resource machine capacity
forjar validate -f forjar.yaml --check-resource-machine-capacity
# Machine capacity: m has 1 resource(s) (within limits)
```

#### Phase 101 — Fleet Insight & Dependency Quality (FJ-1069→FJ-1076)

```bash
# FJ-1069: Fleet resource staleness report
forjar status --state-dir ./state --fleet-resource-staleness-report
# === Fleet Resource Staleness Report ===
#   web: age=2 days, fresh
#   db: age=10 days, STALE (>7d threshold)

# FJ-1070: Resource dependency fan-out limit
forjar validate -f forjar.yaml --check-resource-dependency-fan-out-limit
# Fan-out analysis: all resources within limit (max 10)

# FJ-1071: Resource dependency critical path highlight
forjar graph -f forjar.yaml --resource-dependency-critical-path-highlight
# Critical path (length=3):
#   base-pkg -> app-config -> app-service

# FJ-1072: Machine resource type distribution
forjar status --state-dir ./state --machine-resource-type-distribution
# === Machine Resource Type Distribution ===
#   web: file=3, service=2, package=1

# FJ-1073: Resource tag required keys
forjar validate -f forjar.yaml --check-resource-tag-required-keys
# Tag key analysis: 2 resources missing required keys (env, team, tier)

# FJ-1074: Resource dependency bottleneck detection
forjar graph -f forjar.yaml --resource-dependency-bottleneck-detection
# Bottlenecks:
#   base-pkg (fan-in=3): depended on by app-config, app-service, cron-job

# FJ-1075: Fleet machine health score
forjar status --state-dir ./state --fleet-machine-health-score
# === Fleet Machine Health Score ===
#   web: 75.0/100 (converged=80%, drifted=15%, failed=5%)

# FJ-1076: Resource content drift risk
forjar validate -f forjar.yaml --check-resource-content-drift-risk
# Drift risk scores:
#   app-service (service): risk=6 (base=4, deps=2)
#   app-config (file): risk=4 (base=3, deps=1)
```

#### Phase 102 — Resource Intelligence & Topology Insight (FJ-1077→FJ-1084)

```bash
# FJ-1077: Fleet resource dependency lag report
forjar status --state-dir ./state --fleet-resource-dependency-lag-report
# === Fleet Resource Dependency Lag ===
#   web: 1 lagging (of 2 total)

# FJ-1078: Resource circular dependency depth
forjar validate -f forjar.yaml --check-resource-circular-dependency-depth
# Circular dependency check: ok (0 cycles found)

# FJ-1079: Resource topology cluster analysis
forjar graph -f forjar.yaml --resource-topology-cluster-analysis
# Topology cluster analysis (2 cluster(s)):
#   Cluster 0 (2 member(s)): app-config, base-pkg
#   Cluster 1 (1 member(s)): standalone-cron

# FJ-1080: Machine resource convergence rate trend
forjar status --state-dir ./state --machine-resource-convergence-rate-trend
# === Machine Resource Convergence Rate Trend ===
#   web: 50.0% (1 converged / 2 total)

# FJ-1081: Resource orphan detection (deep)
forjar validate -f forjar.yaml --check-resource-orphan-detection-deep
# Orphan detection: ok (0 unreachable resources)

# FJ-1082: Resource dependency island detection
forjar graph -f forjar.yaml --resource-dependency-island-detection
# Dependency island detection (1 island(s)):
#   standalone-cron

# FJ-1083: Fleet resource apply lag
forjar status --state-dir ./state --fleet-resource-apply-lag
# === Fleet Resource Apply Lag ===
#   web: 0d (generated_at=2026-02-28T00:00:00Z)

# FJ-1084: Resource provider diversity
forjar validate -f forjar.yaml --check-resource-provider-diversity
# Provider diversity: 3 types found (file, package, service)
```

#### Phase 103 — Fleet Analytics & Configuration Quality (FJ-1085→FJ-1092)

```bash
# FJ-1085: Fleet resource error rate trend
forjar status --state-dir ./state --fleet-resource-error-rate-trend
# === Fleet Resource Error Rate Trend ===
#   web: 0.0% error rate (0 failed / 2 total)

# FJ-1086: Resource dependency isolation
forjar validate -f forjar.yaml --check-resource-dependency-isolation
# Dependency isolation: 1 cross-stage dependency found

# FJ-1087: Resource dependency depth histogram
forjar graph -f forjar.yaml --resource-dependency-depth-histogram-analysis
# Depth histogram:
#   depth 0: 1 resource(s)
#   depth 1: 1 resource(s)

# FJ-1088: Machine resource drift recovery time
forjar status --state-dir ./state --machine-resource-drift-recovery-time
# === Machine Resource Drift Recovery Time ===
#   web: 60s estimated (1 drifted resource)

# FJ-1089: Resource tag value consistency
forjar validate -f forjar.yaml --check-resource-tag-value-consistency
# Tag consistency: 1 warning (inconsistent tags in file group)

# FJ-1090: Resource dependency redundancy analysis
forjar graph -f forjar.yaml --resource-dependency-redundancy-analysis
# Redundancy analysis: 1 redundant edge (c->a already reachable via b)

# FJ-1091: Fleet resource config complexity score
forjar status --state-dir ./state --fleet-resource-config-complexity-score
# === Fleet Resource Config Complexity Score ===
#   web: score=30 (2 resources, 2 types)

# FJ-1092: Resource machine distribution balance
forjar validate -f forjar.yaml --check-resource-machine-distribution-balance
# Distribution balance: balanced (1 machine)
```

#### Phase 104 — Operational Maturity & Dependency Governance (FJ-1093→FJ-1100)

```bash
# FJ-1093: Fleet resource maturity index
forjar status --state-dir ./state --fleet-resource-maturity-index
# === Fleet Resource Maturity Index ===
#   web: maturity=0.50 (1 converged, 1 drifted)

# FJ-1094: Resource dependency version drift
forjar validate -f forjar.yaml --check-resource-dependency-version-drift
# Version drift: 0 warnings (no version-pinned dependencies outdated)

# FJ-1095: Resource dependency change impact radius
forjar graph -f forjar.yaml --resource-dependency-change-impact-radius
# Change impact radius:
#   a: 2 downstream resources affected

# FJ-1096: Machine resource convergence stability index
forjar status --state-dir ./state --machine-resource-convergence-stability-index
# === Machine Resource Convergence Stability Index ===
#   web: stability=0.50 (1 converged, 1 drifted)

# FJ-1097: Resource naming length limit
forjar validate -f forjar.yaml --check-resource-naming-length-limit
# Naming length: 0 warnings (all names within limit)

# FJ-1098: Resource dependency sibling analysis
forjar graph -f forjar.yaml --resource-dependency-sibling-analysis
# Sibling analysis:
#   b, c share parent: a

# FJ-1099: Fleet resource drift pattern analysis
forjar status --state-dir ./state --fleet-resource-drift-pattern-analysis
# === Fleet Resource Drift Pattern Analysis ===
#   web: 1 drift pattern (service resources drift most)

# FJ-1100: Resource type coverage per machine
forjar validate -f forjar.yaml --check-resource-type-coverage-per-machine
# Type coverage: m1 has [file, service], m2 has [file] (missing: service)
```

#### Phase 105 — Fleet Resilience & Configuration Hygiene (FJ-1101→FJ-1108)

```bash
# FJ-1101: Fleet resource apply success trend
forjar status --state-dir ./state --fleet-resource-apply-success-trend
# === Fleet Resource Apply Success Trend ===
#   web: 50.0% success (1 converged / 2 total)

# FJ-1102: Resource dependency depth variance
forjar validate -f forjar.yaml --check-resource-dependency-depth-variance
# Dependency depth variance: 2.0 (min=0, max=2, resources=3)

# FJ-1103: Resource dependency fan-in hotspot
forjar graph -f forjar.yaml --resource-dependency-fan-in-hotspot
# Fan-in hotspots:
#   a: fan_in=3 (depended on by: b, c, d)

# FJ-1104: Machine resource drift age distribution
forjar status --state-dir ./state --machine-resource-drift-age-distribution-report
# === Machine Resource Drift Age Distribution ===
#   web: 1 converged, 1 drifted, 0 failed

# FJ-1105: Resource tag key naming
forjar validate -f forjar.yaml --check-resource-tag-key-naming
# Tag key naming: 0 warnings (all keys follow conventions)

# FJ-1106: Cross-machine dependency bridges
forjar graph -f forjar.yaml --resource-dependency-cross-machine-bridge
# Cross-machine bridges:
#   b -> a (m2 -> m1)

# FJ-1107: Fleet resource convergence gap analysis
forjar status --state-dir ./state --fleet-resource-convergence-gap-analysis
# === Fleet Resource Convergence Gap Analysis ===
#   fleet_average: 50.0%
#   web: 50.0% (gap: 0.0%)

# FJ-1108: Resource content length limit
forjar validate -f forjar.yaml --check-resource-content-length-limit
# Content length: 0 resources exceed limit (4096 chars)
```

#### Phase 106 — Dependency Intelligence & Fleet Configuration (FJ-1109→FJ-1116)

```bash
# FJ-1109: Fleet resource type drift correlation
forjar status --state-dir ./state --fleet-resource-type-drift-correlation
# === Fleet Resource Type Drift Correlation ===
#   file: 1 drifted / 1 total (100.0%)
#   service: 1 drifted / 1 total (100.0%)

# FJ-1110: Resource dependency completeness audit
forjar validate -f forjar.yaml --check-resource-dependency-completeness-audit
# Dependency completeness: 3 resources, 2 with deps, 0 missing refs

# FJ-1111: Resource dependency weight analysis
forjar graph -f forjar.yaml --resource-dependency-weight-analysis
# Dependency weights:
#   a: weight=2 (depended on by 2 resources)
#   b: weight=0 (leaf)

# FJ-1112: Machine resource apply cadence report
forjar status --state-dir ./state --machine-resource-apply-cadence-report
# === Machine Resource Apply Cadence Report ===
#   web: 2 resources, estimated cadence: daily

# FJ-1113: Resource machine coverage gap
forjar validate -f forjar.yaml --check-resource-machine-coverage-gap
# Machine coverage: m1 has 1 resource, m2 has 0 (gap detected)

# FJ-1114: Resource dependency topological summary
forjar graph -f forjar.yaml --resource-dependency-topological-summary
# Topological order:
#   1. a (depth 0)
#   2. b (depth 1)
#   3. c (depth 2)

# FJ-1115: Fleet resource drift recovery trend
forjar status --state-dir ./state --fleet-resource-drift-recovery-trend
# === Fleet Resource Drift Recovery Trend ===
#   web: 50.0% recovery (1 converged from 2 total)

# FJ-1116: Resource path depth limit
forjar validate -f forjar.yaml --check-resource-path-depth-limit
# Path depth: 0 resources exceed limit (10 segments)
```

#### Phase 107 — Resource Quality Scoring & Fleet Drift Analytics (FJ-1117→FJ-1124)

```bash
# FJ-1117: Fleet resource quality score
forjar status --state-dir ./state --fleet-resource-quality-score
# === Fleet Resource Quality Score ===
#   web: 75.0% quality (convergence + freshness composite)

# FJ-1118: Resource dependency ordering consistency
forjar validate -f forjar.yaml --check-resource-dependency-ordering-consistency
# Dependency ordering: 3 resources, 0 inconsistencies

# FJ-1119: Resource dependency critical path
forjar graph -f forjar.yaml --resource-dependency-critical-path
# Critical path (length 3): a -> b -> c

# FJ-1120: Machine resource drift pattern classification
forjar status --state-dir ./state --machine-resource-drift-pattern-classification
# === Drift Pattern Classification ===
#   web: 1 chronic, 0 transient, 0 new

# FJ-1121: Resource tag value format
forjar validate -f forjar.yaml --check-resource-tag-value-format
# Tag format: 3 resources checked, 0 warnings

# FJ-1122: Resource dependency cluster analysis
forjar graph -f forjar.yaml --resource-dependency-cluster-analysis
# Dependency clusters:
#   Cluster 0 (3 resources): a, b, c

# FJ-1123: Fleet resource convergence window analysis
forjar status --state-dir ./state --fleet-resource-convergence-window-analysis
# === Convergence Window Analysis ===
#   web: 50.0% converged, window estimate: moderate

# FJ-1124: Resource provider version pinning
forjar validate -f forjar.yaml --check-resource-provider-version-pinning
# Version pinning: 1 pinned / 3 total resources
```

### `forjar watch`

Watch a config file for changes and automatically re-plan.

```bash
forjar watch -f <FILE> [--interval N] [--state-dir DIR] [--apply --yes]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file to watch |
| `--interval` | `2` | Polling interval in seconds |
| `--state-dir` | `state` | Directory for lock files |
| `--apply` | false | Auto-apply on change (requires `--yes`) |
| `--yes` | false | Confirm auto-apply (must be combined with `--apply`) |

Uses filesystem polling (no inotify dependency). On each detected change, forjar re-reads the config and prints an updated plan. Press `Ctrl-C` to stop.

**Watch and plan only (safe):**

```bash
forjar watch -f forjar.yaml
```

**Custom polling interval:**

```bash
forjar watch -f forjar.yaml --interval 5
```

**Auto-apply on change (requires both flags):**

```bash
forjar watch -f forjar.yaml --apply --yes
```

Both `--apply` and `--yes` are required for auto-apply. Passing `--apply` alone will error, preventing accidental unattended applies.

### `forjar logs`

View run logs by machine, run ID, resource, or failure filter.

```bash
forjar logs [OPTIONS]
```

| Flag | Description |
|------|-------------|
| `--machine <NAME>` | Filter by machine name |
| `--run <RUN_ID>` | Filter by run ID |
| `--resource <ID>` | Filter by resource ID |
| `--failures` | Show only failed runs |
| `--script` | Show the executed script |
| `--all-machines` | Show logs from all machines |
| `--follow` | Live streaming during apply |
| `--gc` | Garbage collect old runs |
| `--gc --dry-run` | Show what GC would delete |
| `--gc --keep-failed` | Keep failed run logs during GC |
| `--json` | Structured JSON output with `log_path` |

Run logs are stored at `state/<machine>/runs/<run_id>/` with one `.log` file per resource action. Each log file contains delimited sections: SCRIPT, STDOUT, STDERR, and RESULT.

**Verbosity levels:**

| Flag | Level | Shows |
|------|-------|-------|
| (none) | Normal | Summary only |
| `-v` | Verbose | Per-resource status |
| `-vv` | Very Verbose | Script content and exit codes |
| `-vvv` | Trace | Raw stdout/stderr streamed in real-time |

**Log truncation:** Oversized logs (>16KB by default) keep the first 8KB + last 8KB with a truncation marker, preserving both the setup and error sections.

### `forjar contracts`

Design-by-contract coverage report showing verification level per function.

```bash
forjar contracts --coverage [-f FILE] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--coverage` | required | Show contract coverage report |
| `-f, --file` | `forjar.yaml` | Config file for handler analysis |
| `--json` | false | JSON output |

Reports how many critical-path functions are verified at each level (structural, proved, bounded, runtime, labeled, unlabeled).

### `forjar build`

Build a container image from an `image` resource definition.

```bash
forjar build -f <FILE> --resource <NAME> [--load] [--push] [--sandbox] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `--resource` | required | Resource name (must be `type: image`) |
| `--load` | false | Tar OCI layout and pipe to `docker load` / `podman load` |
| `--push` | false | Push to the built reference's registry via OCI Distribution v1.1, then verify the tag resolves (see below) |
| `--far` | false | Wrap OCI layout in FAR archive (zstd + BLAKE3 Merkle) |
| `--sandbox` | false | Build inside ephemeral container (Docker/Podman) |
| `--json` | false | JSON output |

**Registry push** (`--push`): pushes exactly the reference the build stamped
into the image — `tag:` if the resource declares a full `registry/repo:tag`,
otherwise `name:version` (defaulting to the resource name and `latest`). It
uploads the layer and config blobs, PUTs the manifest to the tag, and then
**re-reads the tag from the registry**; `Push complete` is printed only after
that read-back matches the manifest just pushed. Anything else — unreachable
registry, HTTP 401, rejected upload, tag that will not resolve — is an error
and a non-zero exit, never a skip.

forjar implements **no registry credentials**: there is no Bearer-token
exchange and `~/.docker/config.json` is not read, so an authenticated registry
(Docker Hub, GHCR, ECR, …) answers 401 and the push is refused with that
message. Anonymous-write registries — a local `registry:2`, an internal mirror
— push and verify normally; loopback hosts (`localhost`, `127.0.0.1`) are
addressed over plain HTTP, as with Docker's insecure-registry default. For an
authenticated registry use `--load` and `docker push`, or `--far`.

**Container sandbox builds** (`--sandbox`): starts an ephemeral Docker/Podman
container from the base image, executes resource scripts inside it, extracts
filesystem changes via `docker diff` + `docker cp`, and assembles the result
into an OCI image layout. This produces builds identical to production without
modifying the host system.

### `forjar test`

Run check scripts, behavior specs, convergence tests, or mutation testing.

```bash
forjar test -f <FILE> [-m MACHINE] [-r RESOURCE] [-t TAG] [-g GROUP] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `-m, --machine` | all | Filter to specific machine |
| `-r, --resource` | all | Filter to specific resource |
| `-t, --tag` | all | Filter by resource tag |
| `-g, --group` | all | Test mode: `behavior`, `mutation`, `convergence`, or resource group |
| `--json` | false | JSON output |

Special `--group` values activate test modes:

```bash
forjar test --group behavior     # Load .spec.yaml behavior specs
forjar test --group mutation     # Show mutation operators and report
forjar test --group convergence  # Report convergence property status
```

Mutation and convergence tests auto-detect sandbox backend availability (pepita, docker/podman, chroot).
When Docker or Podman is available, tests run inside **ephemeral containers** with real I/O.
When no backend is available, they run in **simulated** mode using hash-based verification.

### `forjar oci-pack`

Pack a directory into an OCI image layout.

```bash
forjar oci-pack <DIR> --tag <NAME:TAG> [--output <DIR>] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `DIR` | required | Directory to pack |
| `--tag` | required | Image tag (`name:tag`) |
| `--output` | `oci-output` | Output directory for OCI layout |
| `--json` | false | JSON output with manifest |

### `forjar state-query`

FTS5-powered full-text search across all managed resources. Auto-ingests
state files on first query for sub-100ms subsequent searches.

```bash
forjar state-query <QUERY> [--state-dir <DIR>] [--type <TYPE>] [--health] [--timing] [--json] [--csv]
forjar state-query --health [--state-dir <DIR>] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `QUERY` | optional | Search query (e.g., `"bash"`, `"nginx"`) |
| `--state-dir` | `state` | State directory |
| `--type` | all | Filter by resource type |
| `--health` | false | Stack-wide health summary |
| `--timing` | false | Duration stats (avg, p50, p95) |
| `--history` | false | Show resource history |
| `--drift` | false | Show drift status |
| `--json` | false | JSON output |
| `--csv` | false | CSV output |

**Examples:**

```bash
# Search for bash-related resources
forjar state-query "bash" --state-dir state

# Show all packages
forjar state-query "package" --state-dir state --type package

# Stack health dashboard
forjar state-query --health --state-dir state

# JSON output for scripting
forjar state-query "nginx" --state-dir state --json

# Timing statistics
forjar state-query "converged" --state-dir state --timing
```

### `forjar run`

Dispatch-mode task invocation (FJ-2700). Finds a task resource, validates
parameters, prepares the command with `{{ param }}` substitution, and
executes via transport.

```bash
forjar run <TASK> [-f <FILE>] [--param KEY=VALUE ...] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `TASK` | required | Task resource ID to run |
| `-f, --file` | `forjar.yaml` | Config file path |
| `--param` | none | Parameter overrides (repeatable) |
| `--json` | false | JSON output (shows prepared command, no execution) |

**Examples:**

```bash
# Run a task
forjar run deploy-app -f forjar.yaml

# With parameter overrides
forjar run deploy-app --param env=production --param version=2.1

# Preview (JSON mode, no execution)
forjar run deploy-app --param env=staging --json
```

### `forjar bootstrap`

Zero-to-managed machine onboarding (FJ-49). Copies SSH public key,
configures passwordless sudo, and verifies connectivity.

```bash
forjar bootstrap -f <FILE> --machine <MACHINE> [--password]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `--machine` | required | Target machine name |
| `--password` | false | Prompt for password (uses sshpass for initial key copy) |

### `forjar image`

Generate bootable autoinstall ISOs or Android Magisk modules (FJ-52, FJ-54).

```bash
forjar image [-f <FILE>] [-m <MACHINE>] [--user-data] [--base <ISO>] [--android] [-o <OUTPUT>]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `-m, --machine` | auto (if single) | Target machine name |
| `--user-data` | false | Generate Ubuntu autoinstall user-data only |
| `--base` | none | Path to base Ubuntu ISO (triggers ISO generation) |
| `--android` | false | Generate Magisk module ZIP |
| `-o, --output` | varies | Output path |
| `--disk` | `auto-lvm` | Disk layout: `auto-lvm`, `auto-zfs`, or `/dev/path` |
| `--locale` | `en_US.UTF-8` | Locale for autoinstall |
| `--timezone` | `UTC` | Timezone for autoinstall |
| `--json` | false | JSON output |

**Examples:**

```bash
# Generate user-data to stdout
forjar image --user-data -f forjar.yaml -m yoga

# Generate bootable ISO
forjar image --base ubuntu-22.04-live-server-amd64.iso -f forjar.yaml -o yoga.iso

# Generate Android Magisk module
forjar image --android -f forjar.yaml -m pixel -o forjar-magisk.zip
```

### `forjar cross-deps`

Cross-machine dependency analysis (FJ-1424). Reports resource
dependencies that span machine boundaries.

```bash
forjar cross-deps [-f <FILE>] [--json]
```

| Flag | Default | Description |
|------|---------|-------------|
| `-f, --file` | `forjar.yaml` | Config file path |
| `--json` | false | JSON output with structured dependency edges |
