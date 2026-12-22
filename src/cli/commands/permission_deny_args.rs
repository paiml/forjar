use std::path::PathBuf;

/// CLI arguments for the `permission-deny` command.
#[derive(clap::Args, Debug)]
pub struct PermissionDenyArgs {
    /// Append one JSON line per refusal to this file (created with mode 0600)
    #[arg(long)]
    pub log: Option<PathBuf>,
    /// Session name recorded in the log (default: the session id of the event)
    #[arg(long)]
    pub label: Option<String>,
}
