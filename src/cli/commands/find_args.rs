use std::path::PathBuf;

/// CLI arguments for the `find` command.
#[derive(clap::Args, Debug)]
pub struct FindArgs {
    /// Words the file name must contain, all of them, in any letter case (split at white space)
    #[arg(required = true)]
    pub words: Vec<String>,
    /// Directory to scan, on one filesystem (bind mirrors on Linux and unreadable folders are skipped)
    #[arg(long, default_value = ".")]
    pub root: PathBuf,
}
