use std::path::PathBuf;

/// CLI arguments for the `find` command.
#[derive(clap::Args, Debug)]
pub struct FindArgs {
    /// Terms that must all hold, split at white space: kind:file, name:notes, or a bare word
    #[arg(required = true)]
    pub terms: Vec<String>,
    /// Directory to scan, on one filesystem (bind mirrors on Linux and unreadable folders are skipped)
    #[arg(long, default_value = ".")]
    pub root: PathBuf,
    /// Print one JSON object per line
    #[arg(long)]
    pub json: bool,
}
