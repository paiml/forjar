//! Turns one Bash command string into command facts.
//!
//! Anything the walker does not model is refused with [`ShellError::Unmodelled`],
//! never guessed at: a refused command is "not measured", not "allowed".

use bashrs::bash_parser::{BashExpr, BashParser, BashStmt};

/// One simple command the shell would run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandFact {
    /// Program name with any directory prefix removed (`git` for `/usr/bin/git`).
    pub program: String,
    /// First positional argument after global options, if any (`push` for `git push`).
    pub subcommand: Option<String>,
    /// True when a `git push` names a forced update (see [`is_force_arg`]).
    pub forced: bool,
}

/// Why a command could not be turned into facts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellError {
    /// The shell parser rejected the input.
    Parse(String),
    /// The input uses a construct the walker does not model.
    Unmodelled(String),
}

/// Programs that run other programs with arguments the walker cannot see.
const INTERPRETERS: &[&str] = &[
    "sh", "bash", "zsh", "dash", "ksh", "eval", "source", ".", "xargs",
];

/// Programs that run their first positional argument as a command.
const WRAPPERS: &[&str] = &["env", "command", "exec", "nohup", "sudo", "time", "nice"];

/// `git` global options that take a separate value argument.
const GIT_VALUE_OPTS: &[&str] = &["-C", "-c", "--git-dir", "--work-tree", "--namespace"];

/// `git` global options that take no value.
const GIT_FLAG_OPTS: &[&str] = &[
    "--no-pager",
    "-p",
    "-P",
    "--bare",
    "--no-replace-objects",
    "--literal-pathspecs",
    "--no-optional-locks",
];

/// Parses `script` and returns one fact per simple command it would run.
pub fn facts(script: &str) -> Result<Vec<CommandFact>, ShellError> {
    let parser = BashParser::new(script).map_err(|e| ShellError::Parse(format!("{e:?}")))?;
    let mut parser = parser;
    let ast = parser
        .parse()
        .map_err(|e| ShellError::Parse(format!("{e:?}")))?;
    let mut out = Vec::new();
    for stmt in &ast.statements {
        walk(stmt, &mut out)?;
    }
    Ok(out)
}

/// True when a `git push` argument forces the remote ref to move.
///
/// Covers `--force`, `--force-with-lease[=…]`, `--force-if-includes`, `--mirror`,
/// short-flag bundles that contain `f` (`-f`, `-uf`), and `+`-prefixed refspecs.
pub fn is_force_arg(arg: &str) -> bool {
    if arg == "--mirror" || arg == "--force" || arg.starts_with("--force-") {
        return true;
    }
    if arg.starts_with("--") {
        return false;
    }
    if arg.starts_with('+') {
        return true;
    }
    arg.starts_with('-') && arg.get(1..).is_some_and(|flags| flags.contains('f'))
}

fn unmodelled(what: &str) -> ShellError {
    ShellError::Unmodelled(what.to_string())
}

fn walk(stmt: &BashStmt, out: &mut Vec<CommandFact>) -> Result<(), ShellError> {
    match stmt {
        BashStmt::Comment { .. } => Ok(()),
        BashStmt::Command { name, args, .. } => {
            let literals = literal_args(args)?;
            command(name, &literals, out)
        }
        BashStmt::Pipeline { commands, .. } => commands.iter().try_for_each(|c| walk(c, out)),
        BashStmt::AndList { left, right, .. } | BashStmt::OrList { left, right, .. } => {
            walk(left, out)?;
            walk(right, out)
        }
        BashStmt::BraceGroup { body, .. } => body.iter().try_for_each(|c| walk(c, out)),
        BashStmt::Negated { command, .. } => walk(command, out),
        _ => Err(unmodelled("statement form")),
    }
}

fn literal_args(args: &[BashExpr]) -> Result<Vec<String>, ShellError> {
    args.iter()
        .map(|arg| match arg {
            BashExpr::Literal(text) => Ok(text.clone()),
            _ => Err(unmodelled("non-literal argument")),
        })
        .collect()
}

fn command(name: &str, args: &[String], out: &mut Vec<CommandFact>) -> Result<(), ShellError> {
    let program = name.rsplit('/').next().unwrap_or(name);
    if INTERPRETERS.contains(&program) {
        return Err(unmodelled("interpreter or eval"));
    }
    if WRAPPERS.contains(&program) {
        return wrapped(program, args, out);
    }
    if program == "git" {
        return git(args, out);
    }
    out.push(CommandFact {
        program: program.to_string(),
        subcommand: args.first().filter(|a| !a.starts_with('-')).cloned(),
        forced: false,
    });
    Ok(())
}

/// A wrapper runs its first non-assignment argument. Wrapper options are not
/// modelled, so any option is refused rather than skipped.
fn wrapped(program: &str, args: &[String], out: &mut Vec<CommandFact>) -> Result<(), ShellError> {
    let mut idx = 0;
    while let Some(arg) = args.get(idx) {
        if arg.starts_with('-') {
            return Err(unmodelled("wrapper option"));
        }
        if program == "env" && arg.contains('=') {
            idx += 1;
            continue;
        }
        break;
    }
    match args.get(idx) {
        Some(inner) => command(inner, &args[idx + 1..], out),
        None => Ok(()),
    }
}

fn git(args: &[String], out: &mut Vec<CommandFact>) -> Result<(), ShellError> {
    let mut idx = 0;
    while let Some(arg) = args.get(idx) {
        if GIT_VALUE_OPTS.contains(&arg.as_str()) {
            idx += 2;
        } else if GIT_FLAG_OPTS.contains(&arg.as_str())
            || (arg.starts_with("--") && arg.contains('='))
        {
            idx += 1;
        } else if arg.starts_with('-') {
            return Err(unmodelled("git global option"));
        } else {
            break;
        }
    }
    let subcommand = args.get(idx).cloned();
    let forced = match (subcommand.as_deref(), args.get(idx + 1..)) {
        (Some("push"), Some(rest)) => rest.iter().any(|a| is_force_arg(a)),
        _ => false,
    };
    out.push(CommandFact {
        program: "git".to_string(),
        subcommand,
        forced,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{facts, is_force_arg, ShellError};

    fn any_forced(script: &str) -> bool {
        match facts(script) {
            Ok(list) => list.iter().any(|f| f.forced),
            Err(e) => panic!("expected facts for {script:?}, got {e:?}"),
        }
    }

    #[test]
    fn force_push_forms_are_forced() {
        for script in [
            "git push --force",
            "git push -f",
            "git push -uf origin main",
            "git push origin +main:main",
            "git push --force-with-lease",
            "git push --force-with-lease=main origin main",
            "git push --force-if-includes origin main",
            "git push --mirror",
            "git -C dir push -f",
            "git -c core.x=1 push --force origin main",
            "git --git-dir=.git push -f",
            "cd x && git push -f",
            "git status || git push -f",
            "git push -f | cat",
            "{ git push -f; }",
            "/usr/bin/git push -f",
            "env GIT_TRACE=1 git push -f",
            "nohup git push -f",
        ] {
            assert!(any_forced(script), "{script} must be forced");
        }
    }

    #[test]
    fn ordinary_push_and_other_git_are_not_forced() {
        for script in [
            "git push origin main",
            "git push -u origin feat/x",
            "git status",
            "git -C dir log --oneline",
            "git pull --force",
            "ls -la",
        ] {
            assert!(!any_forced(script), "{script} must not be forced");
        }
    }

    #[test]
    fn commands_produce_facts() {
        let list = facts("git push -f origin main && ls").map_err(|e| format!("{e:?}"));
        assert_eq!(
            list.as_ref().map(Vec::len),
            Ok(2),
            "two simple commands: {list:?}"
        );
        if let Ok(list) = list {
            assert_eq!(list[0].program, "git");
            assert_eq!(list[0].subcommand.as_deref(), Some("push"));
            assert_eq!(list[1].program, "ls");
            assert_eq!(list[1].subcommand, None);
        }
    }

    #[test]
    fn comment_only_script_has_no_facts() {
        assert_eq!(facts("# nothing to run"), Ok(Vec::new()));
    }

    #[test]
    fn variable_argument_is_unmodelled() {
        assert!(matches!(
            facts("git push origin $BRANCH"),
            Err(ShellError::Unmodelled(_))
        ));
    }

    #[test]
    fn command_substitution_argument_is_unmodelled() {
        assert!(matches!(
            facts("git push $(echo -f)"),
            Err(ShellError::Unmodelled(_))
        ));
    }

    #[test]
    fn interpreters_are_unmodelled() {
        for script in [
            "bash -c 'git push -f'",
            "eval \"git push -f\"",
            "xargs git push",
        ] {
            assert!(
                matches!(facts(script), Err(ShellError::Unmodelled(_))),
                "{script} must be unmodelled"
            );
        }
    }

    #[test]
    fn wrapper_options_are_unmodelled() {
        assert!(matches!(
            facts("sudo -u root git push -f"),
            Err(ShellError::Unmodelled(_))
        ));
    }

    #[test]
    fn unknown_git_global_option_is_unmodelled() {
        assert!(matches!(
            facts("git --exec-path=/x push -f"),
            Err(ShellError::Unmodelled(_))
        ));
    }

    #[test]
    fn unparsable_script_is_a_parse_error() {
        assert!(matches!(facts("if then fi (("), Err(ShellError::Parse(_))));
    }

    #[test]
    fn force_arg_classification() {
        assert!(is_force_arg("--force"));
        assert!(is_force_arg("-f"));
        assert!(is_force_arg("-uf"));
        assert!(is_force_arg("+main"));
        assert!(!is_force_arg("origin"));
        assert!(!is_force_arg("-u"));
        assert!(!is_force_arg("--set-upstream"));
        assert!(!is_force_arg("-"));
    }
}
