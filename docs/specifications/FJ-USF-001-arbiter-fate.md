# FJ-USF-001 arbiter fate: summary and appendix A

Issue #1583, parent #1582. Source spec: `docs/specifications/FJ-USF-001.md`
Every figure below is copied from a line of that spec, or from
a file named in its row. Figures the spec marks `not measured`
keep that mark here. Nothing in this section was re-measured.

## Arbiter fate summary

### Measured totals

Source: spec section 1.3, line counts from 3 Dec; not re-measured here.

| Slice | Rust files | Lines |
|---|---:|---:|
| Daemon and CLI crate | 223 | 104,738 |
| Decision core crate | 18 | 6,850 |
| Batch crate | 27 | 3,732 |
| Metrics crate | 1 | 182 |
| Monitor web crate | 4 | 932 |
| All Rust | 273 | 116,434 |
| Non-Rust that moves | | 6,192 |
| Moves | | 122,626 |
| Does not move | | 13,574 |
| Total | 1,133 files | 136,200 |

Other spec figures (section 1.3 and 5.2): 87 Rust files are over 500 lines
(76,838 lines). Test files are 91 (35,817 lines). 64 of those (30,524 lines, an
upper bound) name fixtures that use internal names.

### Licence

- Forjar side: `Cargo.toml` line 25 and `crates/forjar-arbiter/Cargo.toml` line 5
  on `main` both read `MIT OR Apache-2.0`. This is the only licence check made here.
- Arbiter source: not checked. Its licence (spec 1.3) is not re-measured.

### Move rule

Taken from the spec's move decisions and sections 5.1 and 5.3.

1. Every arbiter crate moves to forjar. The engine is public. Site configuration
   is not moved.
2. Layout (5.1): `forjar-arbiter-core`, `forjar-arbiter-batch`,
   `forjar-arbiter-metrics`, `forjar-arbiter` (daemon and CLI, split under 500
   lines), `forjar-arbiter-web`.
3. Dependency direction: `forjar-arbiter*` may depend on `forjar-agent`, never the
   reverse (5.1). Spec says a `cargo metadata` test asserts this. Not checked here:
   no such test exists in this tree.
4. Fixtures with internal names are replaced by neutral ones written by hand in the
   PR that moves each test (5.3). Fixtures with internal names never move.
5. Each file over 500 lines is split in the PR that moves it (5.2).
6. Verified-move PRs of up to 1,500 lines are allowed for the arbiter port only (5.2).

### Port order

Steps follow the sized PR series in section 5.2, in order. Each step waits for its gate.

| Step | Content | Waits for |
|---|---|---|
| Step 0 | Empty crates, `VENDORED.md`, token-pattern test, dependency-direction test | Verifier PRs required by section 13.2 merged |
| Step 1 | Core | Step 0 and a review verdict on the spec |
| Step 2 | Batch | Step 1 |
| Step 3 | Metrics | Step 0 |
| Step 4 | Daemon and CLI, in dependency order | Steps 1 to 3, and the matching forjar-agent PR for each dedup row |
| Step 5 | Web view and its end-to-end tests | Step 4 |
| Step 6 | Manifests, verb files, small neutral fixtures | The code they serve |
| Step 7 | Shadow and cutover, handled separately | All of the above |

PR counts (file-rounded at 400 lines): 467 listed, floor 307 by lines. The port-table
total (467) differs from the file count in section 1.3 (463); this summary does not
reconcile the two. With 1,500-line verified moves the floor is 82 (122,626 / 1,500).
The per-step recount by file is not measured.

### Not checked

- Per-file lines and the 76,838-line over-500 sum (quoted from the spec, not re-summed).
- Arbiter line coverage (spec: not measured, section 1.3).
- Elapsed time and merge rate per step (spec: not measured, section 5.2).

## Appendix A: per-file table

The per-file table is not published in this file. The spec counts 339 rows (section 1.3; not re-measured here).

- Row count: not checked (no row list was available to this change).
