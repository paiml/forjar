/// Verdicts on the disk of this computer.
#[derive(clap::Subcommand, Debug)]
pub enum DiskCmd {
    /// Judge free space, TMPDIR and the cleanup of scratch directories
    Comply(DiskComplyArgs),
}

/// Verdicts on what an image installed on this computer.
#[derive(clap::Subcommand, Debug)]
pub enum ImageCmd {
    /// Judge every pinned program by the version it prints when it runs
    Comply(ImageComplyArgs),
}

/// CLI arguments for `image comply`.
#[derive(clap::Args, Debug)]
pub struct ImageComplyArgs {
    /// Path to forjar.yaml, whose pinned versions are asked for
    #[arg(short, long, default_value = "forjar.yaml")]
    pub file: std::path::PathBuf,
    /// The machine in the config that this computer is (needed when several have pins)
    #[arg(short, long)]
    pub machine: Option<String>,
    /// How to print the result
    #[arg(long, value_enum, default_value_t)]
    pub format: super::PrintFormat,
}

/// CLI arguments for `disk comply`.
#[derive(clap::Args, Debug)]
pub struct DiskComplyArgs {
    /// Path to forjar.yaml, whose disk_budget resources say what is asked of the disk
    #[arg(short, long, default_value = "forjar.yaml")]
    pub file: std::path::PathBuf,
    /// The machine in the config that this computer is (needed when several have a budget)
    #[arg(short, long)]
    pub machine: Option<String>,
    /// How to print the result
    #[arg(long, value_enum, default_value_t)]
    pub format: super::PrintFormat,
}

/// CLI arguments for the `comply` command.
#[derive(clap::Args, Debug)]
pub struct ComplyConfigArgs {
    /// Path to forjar.yaml
    #[arg(short, long, default_value = "forjar.yaml")]
    pub file: std::path::PathBuf,
    /// Judge only this rule; NAME=VALUE for a rule that needs a value (repeatable)
    #[arg(long, value_name = "NAME[=VALUE]")]
    pub rule: Vec<String>,
    /// How to print the result
    #[arg(long, value_enum, default_value_t)]
    pub format: super::PrintFormat,
}
