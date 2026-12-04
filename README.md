<p align="center">
  <img src="docs/hero.svg" alt="forjar — Rust-native Infrastructure as Code" width="900" />
</p>

<p align="center">
  <a href="#quick-start">Quick Start</a> &middot;
  <a href="docs/book/src/README.md">Book</a> &middot;
  <a href="docs/specifications/forjar-spec.md">Specification</a> &middot;
  <a href="https://github.com/paiml/forjar-cookbook">Cookbook</a> &middot;
  <a href="docs/book/src/101-reference.md">Reference</a>
</p>

[![CI](https://github.com/paiml/forjar/actions/workflows/ci.yml/badge.svg)](https://github.com/paiml/forjar/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/forjar.svg)](https://crates.io/crates/forjar)
[![Documentation](https://docs.rs/forjar/badge.svg)](https://docs.rs/forjar)
[![MSRV](https://img.shields.io/badge/MSRV-1.89.0-blue)](https://blog.rust-lang.org/)

**Infrastructure as code you can prove, and the harness your agent loops run on.**

forjar is one Rust binary. It reads a `forjar.yaml` of machines and resources,
orders them in a deterministic DAG, and converges each host over SSH or locally.
State is a BLAKE3-hashed lock file in git, so there is no cloud API and no remote
state backend.

It is two things at once:

1. **Provable IaC.** Before anything runs, `forjar prove` checks a set of
   invariants on your config and reports, for each one, whether it is proved,
   checked, or unknown. It never rounds an unknown up to a pass.
2. **Harness and loop engineering.** The read-only verbs are typed tools that
   agents can call over the CLI, MCP or HTTP; verbs that change a machine stay on
   the CLI. Guards are resources that ask the box. Loops
   re-check and converge on a schedule. A loop built from these parts can be
   left running unattended, and you can audit what it did.

## Quick start

```bash
cargo install forjar        # or: curl -fsSL https://raw.githubusercontent.com/paiml/forjar/main/install.sh | sh
forjar init my-infra && cd my-infra
forjar validate -f forjar.yaml
forjar plan -f forjar.yaml --state-dir state
forjar prove -f forjar.yaml
forjar apply -f forjar.yaml
forjar drift --state-dir state
forjar status --state-dir state
```

Prebuilt Linux binaries: [Releases](https://github.com/paiml/forjar/releases) or `cargo binstall forjar`.

## Provable IaC

`plan` diffs the desired state against the lock by hash, with no API calls.
`prove` checks the config. `apply` converges, stops at the first failure and keeps
partial state (Jidoka). `drift` re-hashes what is on the box and runs each task's
`completion_check`.

```bash
forjar graph -f forjar.yaml                      # the dependency DAG, as Mermaid
forjar check -f forjar.yaml                      # run every resource's check script
forjar verify -f forjar.yaml --state-dir state   # re-run tasks and compare outputs
```

Each invariant `prove` reports gets one of four verdicts:

| Verdict | Meaning |
|---|---|
| PROVED | A Lean theorem applies to this config (for example: acyclic, so an apply order exists). |
| CHECKED | A decision procedure, itself verified with Kani, ran on this config and found nothing. |
| UNKNOWN | The resource is opaque (`command`, `exec`, `cron`, `recipe` tasks) and cannot be analysed. |
| FALSIFIED | The invariant does not hold. A hard invariant blocks apply. |

An UNKNOWN fails the run. A config with one opaque task does not pass by default:

```text
[PASS] I2 dependency-completeness: [CHECKED] 1/1 edges resolve
[FAIL] I3 conflict-freedom: [UNKNOWN] 1 declarative targets disjoint; 1 opaque UNANALYZED
error: convergence proof failed: 1 obligation(s) UNKNOWN, 0 FALSIFIED
```

**What is proven, and what is not.** `prove` proves facts about the *config*: an
acyclic order, complete dependencies, no two resources writing the same target,
protected resources kept, inputs pinned. It does not prove that the remote shell
does what the config says. That shell is outside the trusted base, and the
contract says so ([`contracts/provable-iac-v1.yaml`](contracts/provable-iac-v1.yaml)).
The evidence behind the verdicts:

- Lean theorems over abstract models of the DAG, state hashing and the conflict
  detector ([`lean/`](lean/)), built by the `proofs` workflow. They prove the
  model, not the Rust code.
- Kani harnesses over the Rust decision procedures (`src/core/kani_proofs*.rs`).
- Contracts in [`contracts/`](contracts/), one per claim (idempotent apply,
  plan/apply equivalence, destroy/undo round trip, ...); `forjar contracts` lists them.
- Falsification tests, property tests, and nightly mutation testing.

TLA+, Alloy and Verus models are specifications only; no CI job checks them, so
no verdict rests on them. Design: [`provable-iac.md`](docs/specifications/provable-iac.md).

## Harness and loop engineering

An agent harness needs tools it can call without asking, checks that ask the
machine instead of trusting a log, and loops that converge and stop. forjar ships
each part:

**Verbs as tools.** One registry of read-only verbs (validate, plan, graph, ...)
is served three ways: the CLI, an MCP server on stdio, and HTTP. Each tool says it
is read-only (`readOnlyHint`). `apply`, `run` and the loops are CLI-only. The config
keys that would make `plan` run a command (`ambient_inputs`, a `sops`/`op` secrets
provider, `output_equivalence: !command`) are removed before an agent-called verb
runs, and the output says so (`src/core/unattended.rs`).

```bash
forjar mcp --schema                              # the MCP tool list as JSON
forjar verb list
forjar verb schema plan                          # a verb's input and output JSON Schema
forjar verb call validate --json '{"path":"forjar.yaml"}'
```

`forjar verb serve` serves the same verbs over HTTP under `/v1/verbs`. It
binds to loopback by default because it has no authentication.

**Guards are resources.** A `task` declares the work in `command` and the proof
that it is done in `completion_check`. `drift` runs the check on the box and
reads its exit code, so "done" is a fact about the machine, not about a log:

```yaml
resources:
  model-cache:
    type: task
    machine: host
    task_mode: batch            # batch | pipeline | service | dispatch
    command: "fetch-weights --to /srv/agent/weights"
    completion_check: "test -s /srv/agent/weights/model.apr"
    depends_on: [work-dir]
```

**Loops.** Each loop has a bound you set:

```bash
forjar agent -f forjar.yaml --state-dir state --pull --interval 10 --max-iterations 3
forjar run <task>                                # run one dispatch-mode task
forjar rules validate -f <rulebook.yaml>         # check an event-driven rulebook
```

`agent` is the pull loop: it detects drift and converges only with `--auto-apply`.
`forjar watch` re-plans when the config changes, and applies only with
`--apply --yes`. `rules serve` evaluates webhooks
against a rulebook; it does not run actions yet. `cron` resources and
`policy.pre_apply` / `post_apply` hooks cover scheduled and gated work.

**Runner seats.** The `ec2_spot_seat` resource launches a spot instance that
registers as a GitHub Actions runner. `cloud_instance`, `ami_bake` and the runner
pool planner are partial: their types and decision functions exist, but they
cannot be applied end to end yet.

**Reviewed before push.** `scripts/quorum-gate.sh`, run by the pre-push hook,
refuses a push unless a receipt bound to the exact diff shows reviewers from
more than one model family tried to refute the change
([`docs/specifications/quorum-spec.md`](docs/specifications/quorum-spec.md)).

> **Roadmap, not shipped.** `crates/forjar-arbiter` (an arbiter daemon that
> decides, dispatches review lanes and arms merges) and `crates/forjar-agent` (the
> quorum and lane engine) are skeletons with `publish = false`. Their design is
> [`FJ-USF-001`](docs/specifications/FJ-USF-001.md). Nothing in this README depends
> on them.

## Benchmarks

<!-- BENCH-TABLE-START -->

| Operation | Input | Mean | 95% CI |
|---|---|---|---|
| BLAKE3 hash | 1 MB file | 172 us | +/- 0.4 us |
| YAML parse | 500 B config | 20.7 us | +/- 0.2 us |
| Topo sort | 100 nodes | 34.6 us | +/- 0.4 us |
| Copia delta | 4 MB, 2% change | 1.18 ms | +/- 0.01 ms |

<!-- BENCH-TABLE-END -->

A four-row snapshot (Criterion.rs, 100 samples, 3 s warm-up). Running
`scripts/update_bench_table.sh` replaces it with every row `cargo bench` reports.
Fuller tables are in the [reference](docs/book/src/101-reference.md#benchmarks).

## Documentation

- [Book](docs/book/src/README.md), including [configuration](docs/book/src/02-configuration.md),
  [resource types](docs/book/src/03-resources.md), [formal verification](docs/book/src/13-formal-verification.md),
  [agent infrastructure](docs/book/src/16-agent-infrastructure.md) and [tasks](docs/book/src/61-task-runtime.md).
- [Reference](docs/book/src/101-reference.md): build semantics, the store, cargo
  features, C dependencies, claims C1–C10, testing. [Cookbook](https://github.com/paiml/forjar-cookbook): runnable recipes.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Run `make all` before a pull request;
new code needs tests (the line-coverage floor is 95%). A bug report needs
`forjar --version`, your OS and a minimal `forjar.yaml` that reproduces it.

## License

MIT OR Apache-2.0
