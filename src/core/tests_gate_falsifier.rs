//! Tests for the `gate prove` falsifier (forjar#1984): exact single-line replace.

use super::gate_falsifier::{apply_falsifier, falsifier_diff};

fn ok(target: &str, old: &str, new: &str) -> String {
    apply_falsifier(target, old, new).unwrap()
}

fn diff_of(target: &str, old: &str, new: &str) -> String {
    falsifier_diff(target, old, new).unwrap()
}

fn err_of(target: &str, old: &str, new: &str) -> String {
    apply_falsifier(target, old, new).unwrap_err().to_string()
}

#[test]
fn replaces_one_line_and_keeps_the_newline_shape() {
    assert_eq!(ok("a\nb\nc\n", "b", "B"), "a\nB\nc\n");
    assert_eq!(ok("a\nb", "b", "B"), "a\nB");
}

#[test]
fn absent_empty_or_crlf_lines_do_not_apply() {
    assert!(err_of("a\nb\n", "x", "X").contains("does not apply"));
    assert!(err_of("", "b", "B").contains("does not apply"));
    assert!(err_of("a\r\nb\r\n", "b", "B").contains("does not apply"));
}

#[test]
fn two_matching_lines_are_ambiguous() {
    let err = err_of("b\nb\n", "b", "B");
    assert!(err.contains("ambiguous") && err.contains('2'), "{err}");
}

#[test]
fn a_line_match_is_exact_with_no_trim() {
    assert!(err_of("b\n", "b ", "B").contains("does not apply"));
}

#[test]
fn an_empty_old_line_is_rejected() {
    assert!(err_of("a\n", "", "X").contains("old line is empty"));
}

#[test]
fn old_line_is_a_literal_not_a_pattern() {
    assert_eq!(ok("a*\naaa\n", "a*", "Z"), "Z\naaa\n");
    assert!(err_of("aaa\n", "a*", "Z").contains("does not apply"));
}

#[test]
fn quotes_and_equals_signs_match_verbatim() {
    assert_eq!(ok("x = \"1\"\n", "x = \"1\"", "x = \"2\""), "x = \"2\"\n");
}

#[test]
fn an_empty_new_line_blanks_the_match() {
    assert_eq!(ok("a\nb\n", "b", ""), "a\n\n");
}

#[test]
fn falsifier_diff_names_the_replaced_line_and_shows_only_that_change() {
    assert_eq!(diff_of("a\nb\nc\n", "b", "B"), "@@ -2,1 +2,1 @@\n-b\n+B\n");
}

#[test]
fn falsifier_diff_of_a_blank_replacement_ends_with_an_empty_plus_line() {
    assert_eq!(diff_of("a\nb", "b", ""), "@@ -2,1 +2,1 @@\n-b\n+\n");
}

#[test]
fn falsifier_diff_carries_quote_characters_verbatim() {
    assert_eq!(
        diff_of("x = \"1\"\n", "x = \"1\"", "x = \"2\""),
        "@@ -1,1 +1,1 @@\n-x = \"1\"\n+x = \"2\"\n"
    );
}

#[test]
fn falsifier_diff_of_an_absent_line_is_an_error_with_no_diff() {
    let err = falsifier_diff("a\n", "x", "X").unwrap_err().to_string();
    assert!(
        err.contains("does not apply") && !err.contains("@@"),
        "{err}"
    );
}

#[test]
fn falsifier_diff_of_an_ambiguous_line_is_an_error_with_no_diff() {
    let err = falsifier_diff("b\nb\n", "b", "B").unwrap_err().to_string();
    assert!(err.contains("ambiguous") && !err.contains("@@"), "{err}");
}

#[test]
fn falsifier_diff_of_an_identical_replacement_is_empty() {
    assert_eq!(diff_of("a\nb\n", "b", "b"), "");
}
