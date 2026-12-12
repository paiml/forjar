//! Tests for the replay `matched N/M` line (forjar#2010).

use super::replay_count::format_matched;

#[test]
fn renders_partial_match() {
    assert_eq!(format_matched(7, 9), "matched 7/9");
}

#[test]
fn renders_full_match() {
    assert_eq!(format_matched(9, 9), "matched 9/9");
}

#[test]
fn renders_empty_run() {
    assert_eq!(format_matched(0, 0), "matched 0/0");
}

#[test]
fn renders_zero_matched() {
    assert_eq!(format_matched(0, 4), "matched 0/4");
}

#[test]
fn has_no_newline() {
    assert!(!format_matched(7, 9).contains('\n'));
}
