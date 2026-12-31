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
    if let Some(why) = mode_conflict(args, format) {
        return Some(why);
    }
    let looks = [ApplyFormat::Graph, ApplyFormat::Cost, ApplyFormat::Check];
    if looks.contains(&format) && !already_looks(args, format) {
        return Some("--format graph, cost and check need --dry-run: nothing was applied");
    }
    None
}

/// Does a separate read-only mode flag silently override (or get overridden by) `format`?
fn mode_conflict(args: &ApplyArgs, format: ApplyFormat) -> Option<&'static str> {
    if args.output_scripts.is_some() {
        return Some("--output-scripts and --format ask for two different outputs; keep one");
    }
    if args.diff_only && !matches!(format, ApplyFormat::Text | ApplyFormat::Json) {
        return Some("--diff-only and --format ask for two different outputs; keep one");
    }
    None
}

/// Has the caller already asked only to look, either with `--dry-run` or with
/// the older read-only spelling of the same `format`?
/// (`--dry-run-verbose` dispatches to `cmd_apply_dry_run_graph`, matching `contradicted`.)
fn already_looks(args: &ApplyArgs, format: ApplyFormat) -> bool {
    args.dry_run
        || match format {
            ApplyFormat::Graph => args.dry_run_graph || args.dry_run_verbose,
            ApplyFormat::Cost => args.dry_run_cost,
            ApplyFormat::Check => args.check,
            _ => false,
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn with_format(format: ApplyFormat) -> ApplyArgs {
        let mut args = ApplyArgs::default();
        args.print.format = Some(format);
        args
    }

    #[test]
    fn dry_run_graph_and_equivalent_look_flags_agree_with_matching_format() {
        let mut graph = with_format(ApplyFormat::Graph);
        graph.dry_run_graph = true;
        settle(&mut graph).unwrap();
        assert!(graph.dry_run_graph);

        let mut verbose = with_format(ApplyFormat::Graph);
        verbose.dry_run_verbose = true;
        settle(&mut verbose).unwrap();
        assert!(verbose.dry_run_graph);

        let mut cost = with_format(ApplyFormat::Cost);
        cost.dry_run_cost = true;
        settle(&mut cost).unwrap();
        assert!(cost.dry_run_cost);

        let mut check = with_format(ApplyFormat::Check);
        check.check = true;
        settle(&mut check).unwrap();
        assert!(check.check);
    }

    #[test]
    fn look_only_formats_without_any_look_flag_are_still_refused() {
        for format in [ApplyFormat::Graph, ApplyFormat::Cost, ApplyFormat::Check] {
            let mut args = with_format(format);
            args.yes = true;
            let err = settle(&mut args).unwrap_err().into_message();
            assert!(err.contains("--dry-run"), "{format:?}: {err}");
        }
    }

    fn assert_contradicted(mut args: ApplyArgs, label: &str) {
        let err = settle(&mut args).unwrap_err().into_message();
        assert!(
            err.contains("two different outputs"),
            "{label}: expected conflict error, got: {err}"
        );
    }

    #[test]
    fn mismatched_look_flags_remain_refused() {
        for dry_run in [false, true] {
            for format in [ApplyFormat::Cost, ApplyFormat::Check] {
                let mut args = with_format(format);
                args.dry_run = dry_run;
                args.dry_run_graph = true;
                assert_contradicted(args, &format!("dry_run={dry_run} graph+{format:?}"));
            }
            for format in [
                ApplyFormat::Check,
                ApplyFormat::Text,
                ApplyFormat::Json,
                ApplyFormat::Events,
                ApplyFormat::Cost,
            ] {
                let mut args = with_format(format);
                args.dry_run = dry_run;
                args.dry_run_verbose = true;
                assert_contradicted(args, &format!("dry_run={dry_run} verbose+{format:?}"));
            }
        }
    }

    #[test]
    fn diff_only_beside_incompatible_formats_is_refused() {
        for format in [
            ApplyFormat::Check,
            ApplyFormat::Graph,
            ApplyFormat::Cost,
            ApplyFormat::Events,
        ] {
            let mut args = with_format(format);
            args.dry_run = true;
            args.diff_only = true;
            let err = settle(&mut args).unwrap_err().into_message();
            assert!(
                err.contains("--diff-only") && err.contains("--format"),
                "{format:?}: {err}"
            );
        }

        let mut check_no_dry = with_format(ApplyFormat::Check);
        check_no_dry.check = true;
        check_no_dry.diff_only = true;
        let err = settle(&mut check_no_dry).unwrap_err().into_message();
        assert!(err.contains("--diff-only"), "{err}");
    }

    #[test]
    fn diff_only_with_text_or_json_format_is_allowed() {
        let mut text = with_format(ApplyFormat::Text);
        text.diff_only = true;
        settle(&mut text).unwrap();
        assert!(!text.json);

        let mut json = with_format(ApplyFormat::Json);
        json.diff_only = true;
        settle(&mut json).unwrap();
        assert!(json.json);
    }

    #[test]
    fn output_scripts_beside_any_format_is_refused() {
        for format in [
            ApplyFormat::Check,
            ApplyFormat::Graph,
            ApplyFormat::Cost,
            ApplyFormat::Json,
            ApplyFormat::Events,
            ApplyFormat::Text,
        ] {
            let mut args = with_format(format);
            args.dry_run = true;
            args.output_scripts = Some(PathBuf::from("/tmp/forjar-scripts"));
            let err = settle(&mut args).unwrap_err().into_message();
            assert!(
                err.contains("--output-scripts") && err.contains("--format"),
                "{format:?}: {err}"
            );
        }
    }

    #[test]
    fn diff_only_and_output_scripts_without_format_stay_valid() {
        let mut diff = ApplyArgs {
            diff_only: true,
            ..Default::default()
        };
        settle(&mut diff).unwrap();

        let mut scripts = ApplyArgs {
            output_scripts: Some(PathBuf::from("/tmp/forjar-scripts")),
            ..Default::default()
        };
        settle(&mut scripts).unwrap();
    }
}
