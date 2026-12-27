//! PMAT-1557: the flags of `forjar apply` that say what is printed.

/// What `apply` prints.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyFormat {
    /// Lines for a reader
    Text,
    /// One JSON document
    Json,
    /// The order of execution (with --dry-run)
    Graph,
    /// How many resources are created, updated and destroyed (with --dry-run)
    Cost,
    /// The result of every check script (with --dry-run); exits 1 when changes are needed
    Check,
}

/// What to print, flattened into [`super::ApplyArgs`].
#[derive(clap::Args, Debug, Default)]
pub struct ApplyPrintArgs {
    /// What to print; graph, cost and check need --dry-run
    #[arg(long, value_enum)]
    pub format: Option<ApplyFormat>,

    /// FJ-270: Output mode — 'events' for newline-delimited JSON events
    #[arg(long)]
    pub output: Option<String>,
}
