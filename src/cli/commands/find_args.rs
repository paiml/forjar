use std::path::PathBuf;

/// CLI arguments for the `find` command.
#[derive(clap::Args, Debug)]
pub struct FindArgs {
    /// Terms that must all hold: kind:KIND, name:TEXT or a bare word (split at white space)
    #[arg(required = true)]
    pub terms: Vec<String>,
    /// Directory to scan, on one filesystem (bind mirrors on Linux and unreadable folders are skipped)
    #[arg(long, default_value = ".")]
    pub root: PathBuf,
    /// Print one JSON object per line
    #[arg(long)]
    pub json: bool,
    /// Answer from the list that find-index wrote to FILE, without a scan
    #[arg(long, value_name = "FILE")]
    pub db: Option<PathBuf>,
    /// With --db: refuse a list older than AGE, such as 30m, 12h or 2d
    #[arg(long, value_name = "AGE", requires = "db")]
    pub max_age: Option<String>,
}

/// CLI arguments for the `find-index` command.
#[derive(clap::Args, Debug)]
pub struct FindIndexArgs {
    /// Directory to scan, by the same rules as `find`
    #[arg(long)]
    pub root: PathBuf,
    /// List file; the old one stays in use until the new one is complete
    #[arg(long, value_name = "FILE")]
    pub db: PathBuf,
}
