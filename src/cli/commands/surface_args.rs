/// How a command prints its result.
#[derive(clap::ValueEnum, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrintFormat {
    /// Lines for a reader
    #[default]
    Text,
    /// One JSON document
    Json,
}

/// CLI arguments for the `surface` command.
#[derive(clap::Args, Debug)]
pub struct SurfaceArgs {
    /// How to print the list
    #[arg(long, value_enum, default_value_t)]
    pub format: PrintFormat,
}
