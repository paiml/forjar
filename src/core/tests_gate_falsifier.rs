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
    assert_eq!(
        diff_of("a\nb", "b", ""),
        "@@ -2,1 +2,1 @@\n-b\n\\ No newline at end of file\n+\n\\ No newline at end of file\n"
    );
}

#[test]
fn falsifier_diff_marks_a_last_line_with_no_final_newline_on_both_sides() {
    assert_eq!(
        diff_of("a\nb", "b", "B"),
        "@@ -2,1 +2,1 @@\n-b\n\\ No newline at end of file\n+B\n\\ No newline at end of file\n"
    );
    // A trailing newline, a replaced line that is not last, or a line that is
    // not the replaced one: no marker.
    assert_eq!(diff_of("a\nb\n", "b", "B"), "@@ -2,1 +2,1 @@\n-b\n+B\n");
    assert_eq!(diff_of("a\nb\nc", "b", "B"), "@@ -2,1 +2,1 @@\n-b\n+B\n");
    assert_eq!(diff_of("a\nb", "a", "A"), "@@ -1,1 +1,1 @@\n-a\n+A\n");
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

#[test]
fn falsifier_diff_of_a_multi_line_new_string_emits_one_plus_row_per_line() {
    assert_eq!(
        diff_of("a\nb\nc\n", "b", "X\nY"),
        "@@ -2,1 +2,2 @@\n-b\n+X\n+Y\n"
    );
}

#[test]
fn falsifier_diff_of_a_multi_line_old_string_is_an_error_with_no_diff() {
    // apply_falsifier matches whole lines, so a multi-line old string never applies.
    assert!(err_of("a\nb\nc\n", "b\nc", "X").contains("does not apply"));
    let err = falsifier_diff("a\nb\nc\n", "b\nc", "X")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("does not apply") && !err.contains("@@"),
        "{err}"
    );
}

/// Applies a hunk from `falsifier_diff` to `target`. Each row keeps its line
/// terminator; a `\ No newline at end of file` row drops the terminator of the
/// row before it. The `-` rows must be the lines it replaces, and both header
/// counts must match the rows that follow.
fn apply_hunk(target: &str, hunk: &str) -> String {
    let mut rows = hunk.lines();
    let header = rows.next().unwrap();
    let mut words = header.split_whitespace();
    assert_eq!(words.next(), Some("@@"), "{header}");
    let (start, old_count) = parse_range(words.next().unwrap(), '-');
    let (new_start, new_count) = parse_range(words.next().unwrap(), '+');
    assert_eq!(start, new_start, "{header}");
    let mut body: Vec<(char, String)> = Vec::new();
    for row in rows {
        if row.starts_with('\\') {
            body.last_mut().unwrap().1.pop();
        } else {
            let (sign, text) = row.split_at(1);
            body.push((sign.chars().next().unwrap(), format!("{text}\n")));
        }
    }
    let texts = |sign: char| -> Vec<String> {
        body.iter()
            .filter(|(s, _)| *s == sign)
            .map(|(_, text)| text.clone())
            .collect()
    };
    let (old, new) = (texts('-'), texts('+'));
    assert_eq!((old.len(), new.len()), (old_count, new_count), "{header}");
    let lines: Vec<&str> = target.split_inclusive('\n').collect();
    let at = start - 1;
    assert_eq!(lines[at..at + old_count].concat(), old.concat(), "{header}");
    format!(
        "{}{}{}",
        lines[..at].concat(),
        new.concat(),
        lines[at + old_count..].concat()
    )
}

fn parse_range(word: &str, sign: char) -> (usize, usize) {
    let (start, count) = word.strip_prefix(sign).unwrap().split_once(',').unwrap();
    (start.parse().unwrap(), count.parse().unwrap())
}

#[test]
fn applying_a_multi_line_falsifier_hunk_reproduces_apply_falsifier() {
    let cases = [
        ("a\nb\nc\n", "b", "X\nY"),
        ("a\nb\nc\n", "b", "X\n"),
        ("a\nb", "b", "\nY\n"),
        ("a\nb\nc\n", "b", ""),
        ("a\nb", "b", ""),
        ("a\nb", "b", "B"),
        ("a\nb\n", "b", "B"),
        ("a\nb\nc", "b", "B"),
        ("a\nb", "a", "A"),
    ];
    for (target, old, new) in cases {
        assert_eq!(
            apply_hunk(target, &diff_of(target, old, new)),
            ok(target, old, new),
            "{target:?} {old:?} {new:?}"
        );
    }
}
