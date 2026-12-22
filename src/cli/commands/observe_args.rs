/// CLI arguments for the `observe` command.
#[derive(clap::Args, Debug)]
pub struct ObserveArgs {
    /// Host name recorded on each row (default: the kernel hostname)
    #[arg(long)]
    pub host: Option<String>,
}
