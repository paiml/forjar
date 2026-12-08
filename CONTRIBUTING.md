# Contributing to Forjar

## Development Setup

```bash
# Clone and build
git clone https://github.com/paiml/forjar.git
cd forjar
cargo build

# Run tests
cargo test

# Run lints
cargo clippy -- -D warnings
cargo fmt --check
```

## Quality Gates

All contributions must pass:

- **Tests**: `cargo test` (12000+ tests, 95%+ line coverage)
- **Clippy**: `cargo clippy -- -D warnings` (zero warnings)
- **Format**: `cargo fmt --check`
- **Deny**: `cargo deny check` (supply chain security)
- **File size**: No source file over 500 lines
- **Complexity**: All functions TDG grade A (cyclomatic <= 10)

## Pull Request Process

1. Fork the repository and create your branch from `main`
2. Add tests for any new functionality
3. Ensure all quality gates pass
4. Update CHANGELOG.md with your changes
5. Submit a pull request with a clear description
6. **Name the roadmap ticket** (`PMAT-<n>`, a row of `docs/roadmaps/roadmap.yaml`) in the branch name, the PR title or the PR body, in upper case as written, e.g. `feat/PMAT-225-release-goal` or `fix: ... (PMAT-225)`. Release gate T (`scripts/dogfood/tagged.sh`) links every merged PR to the release it shipped in through that id; a PR that names none fails it ("name no roadmap ticket in branch, title or body"). A GitHub issue number (`#1234`) is not a roadmap ticket; if the work has no row, add one with `pmat work`, or declare an alias with `scripts/release-goal.sh alias STRAY OWNER`. Branch and title are read first, then the body.

## Filing Tickets

The tracker has a cap of 50 open tickets. File complete or not at all:

1. **Look for the group ticket first.** If an open group, master or train ticket covers the work, add a checklist line there instead of opening a new ticket.
2. **File with the helper:** `scripts/file-ticket.sh --parent <N> --title "..." --body-file body.md`. It creates the ticket, links it as a sub-issue of its parent, sets the parent's milestone and adds `triaged`. It refuses when no parent is given.
3. **At 50 open, fold or close another ticket** before filing a new one.
4. **Review follow-ups, CI reds and flake reports** go into the existing master as a checklist line, unless a PR will close them on its own.

`scripts/ticket-triage-count.sh` prints the nightly count (open, no_parent, no_milestone, no_triaged, over_cap). It is a nightly report, not a PR check; `not_measured` (rc 3) means the read failed.
