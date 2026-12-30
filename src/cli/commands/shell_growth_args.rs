use std::path::PathBuf;

/// CLI arguments for the `shell-growth` command.
#[derive(clap::Args, Debug)]
pub struct ShellGrowthArgs {
    /// The git repository; only its objects are read
    #[arg(long)]
    pub repo: PathBuf,
    /// The ref to compare with; the merge base with head is used
    #[arg(long)]
    pub base: String,
    /// The ref that is judged
    #[arg(long, default_value = "HEAD")]
    pub head: String,
    /// Print the facts as one JSON document
    #[arg(long)]
    pub json: bool,
}
