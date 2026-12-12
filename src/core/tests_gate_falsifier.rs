//! Tests for the `gate prove` falsifier (forjar#1984): exact single-line replace.

use super::gate_falsifier::apply_falsifier;

fn err_of(target: &str, old: &str, new: &str) -> String {
    apply_falsifier(target, old, new).unwrap_err().to_string()
}

#[test]
fn replaces_one_line_and_keeps_the_newline_shape() {
    assert_eq!(
        apply_falsifier("a\nb\nc\n", "b", "B"),
        Ok("a\nB\nc\n".to_string())
    );
    assert_eq!(apply_falsifier("a\nb", "b", "B"), Ok("a\nB".to_string()));
}

#[test]
fn absent_empty_or_crlf_lines_do_not_apply() {
    assert!(err_of("a\nb\n", "x", "X").contains("does not apply"));
    assert!(err_of("", "b", "B").contains("does not apply"));
    // A CRLF line is "b\r", so the bare "b" does not match it.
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
    assert_eq!(
        apply_falsifier("a*\naaa\n", "a*", "Z"),
        Ok("Z\naaa\n".to_string())
    );
    assert!(err_of("aaa\n", "a*", "Z").contains("does not apply"));
}

#[test]
fn quotes_and_equals_signs_match_verbatim() {
    assert_eq!(
        apply_falsifier("x = \"1\"\n", "x = \"1\"", "x = \"2\""),
        Ok("x = \"2\"\n".to_string())
    );
}

#[test]
fn an_empty_new_line_blanks_the_match() {
    assert_eq!(apply_falsifier("a\nb\n", "b", ""), Ok("a\n\n".to_string()));
}
