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
