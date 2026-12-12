//! Replay match count line (forjar#2010, master #1297).

/// Renders the `matched N/M` line for a replay run.
///
/// Infallible and pure: the rule that decides what counts as matched is
/// not part of this function, which only formats the two numbers.
pub fn format_matched(matched: usize, total: usize) -> String {
    format!("matched {matched}/{total}")
}
