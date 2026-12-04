use super::*;

#[test]
fn diverged_echoes_the_marker_to_stdout_and_stderr() {
    assert_eq!(
        diverged("exec_start_diverged:a:", "$LIVE"),
        r#"__fj_m='exec_start_diverged:a:'$LIVE; echo "$__fj_m"; echo "$__fj_m" >&2"#
    );
}

#[test]
fn diverged_quotes_a_prefix_containing_a_single_quote() {
    // The prefix is one shell word: a `'` must close, escape and reopen the quote, not end the command.
    assert_eq!(
        diverged("it's", "$LIVE"),
        r#"__fj_m='it'"'"'s'$LIVE; echo "$__fj_m"; echo "$__fj_m" >&2"#
    );
}
