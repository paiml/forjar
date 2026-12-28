//! `apply --format`: one word for what is printed (#1557).
//!
//! It sets the older flags that the rest of `apply` reads, so an old spelling
//! and its `--format` can not come to differ. A format that only a dry run can
//! print is refused without `--dry-run`: asking to look must never apply.

use super::commands::{ApplyArgs, ApplyFormat, ApplyPrintArgs};
use crate::core::error::ForjarError;

/// Does a flag from before `--format` ask for something else than `format`?
/// Each one that is given counts, not only the first.
fn contradicted(args: &ApplyArgs, format: ApplyFormat) -> bool {
    let text = args.dry_run_diff || args.dry_run_summary || args.dry_run_shell;
    let graph = args.dry_run_verbose || args.dry_run_graph;
    let json = args.json || args.dry_run_json;
    let older = [
        (text, ApplyFormat::Text),
        (graph, ApplyFormat::Graph),
        (args.dry_run_cost, ApplyFormat::Cost),
        (args.check, ApplyFormat::Check),
        (json, ApplyFormat::Json),
        (output_of(&args.print).is_some(), ApplyFormat::Events),
    ];
    older.iter().any(|(on, asks)| *on && *asks != format)
}

fn format_of(print: &ApplyPrintArgs) -> Option<ApplyFormat> {
    print.format
}

/// The word of `--output`, which `apply` compares with `events`.
pub(super) fn output_of(print: &ApplyPrintArgs) -> Option<&str> {
    print.output.as_deref()
}

/// Check `--format` against the other flags, then set the flags it stands for.
pub(super) fn settle(args: &mut ApplyArgs) -> Result<(), ForjarError> {
    if output_of(&args.print).is_some_and(|word| word != "events") {
        let why =
            "--output takes only `events`; it names no file and no other format: see --format";
        return Err(ForjarError::validation(why));
    }
    let Some(format) = format_of(&args.print) else {
        return Ok(());
    };
    if let Some(why) = fault(args, format) {
        return Err(ForjarError::validation(why));
    }
    set_flag(args, format);
    Ok(())
}

/// Why `format` can not go with the other flags.
fn fault(args: &ApplyArgs, format: ApplyFormat) -> Option<&'static str> {
    if contradicted(args, format) {
        return Some("--format and an older flag ask for two different outputs; keep --format");
    }
    let looks = [ApplyFormat::Graph, ApplyFormat::Cost, ApplyFormat::Check];
    if looks.contains(&format) && !args.dry_run {
        return Some("--format graph, cost and check need --dry-run: nothing was applied");
    }
    None
}

/// Set the older flag that `format` stands for.
fn set_flag(args: &mut ApplyArgs, format: ApplyFormat) {
    args.json |= format == ApplyFormat::Json;
    args.dry_run_graph |= format == ApplyFormat::Graph;
    args.dry_run_cost |= format == ApplyFormat::Cost;
    args.check |= format == ApplyFormat::Check;
    if format == ApplyFormat::Events {
        args.print.output = Some("events".to_string());
    }
}
