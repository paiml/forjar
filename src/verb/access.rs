//! Who may run a verb, and the one place that asks.
//!
//! A verb states its [`Access`]. An interface states only how it knows the
//! [`Caller`]. [`dispatch`] compares the two. `VerbSpec::invoke` wants a
//! [`Checked`], which only this module can make, so an interface cannot forget
//! the check. That does not stop code that sets out to avoid it.

use serde_json::Value;

use super::VerbSpec;

/// Who may run a verb. There is no default: every row says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Anyone. Only for a verb that answers whether the program is alive.
    Open,
    /// Only a known caller.
    Caller,
}

/// How an interface knows who is calling. An interface that knows nobody passes
/// `None`; the row says whether a caller is needed, and [`dispatch`] asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    /// The user who started the program: the command line, and MCP over stdio.
    ProgramUser,
    /// NOT A LOGIN. Whoever reached the HTTP port; nothing about them is
    /// proven. It keeps the local server working until requests carry a token,
    /// and is then removed, not extended.
    UnprovenHttp,
}

/// Proof that [`dispatch`] let a call through. Only this module can make one.
#[derive(Debug)]
pub struct Checked(());

/// Why a verb gave no result. Each interface translates it into its own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerbError {
    /// The verb needs a caller and the interface knew none. It did not run.
    NoCaller,
    /// The input type of the verb cannot decode the input. It did not run.
    InvalidInput(String),
    /// The verb ran and failed.
    Failed(String),
}

impl std::fmt::Display for VerbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VerbError::NoCaller => f.write_str("this verb needs a known caller"),
            VerbError::InvalidInput(why) | VerbError::Failed(why) => f.write_str(why),
        }
    }
}

/// Run a verb. Every interface calls this; calling `invoke` itself does not
/// compile. The fields of a row are public, so a changed copy of a row could
/// state another access; a test allows no other file to write `Access::Open`.
///
/// The caller is checked first, so a refusal here says nothing about the input.
/// The input is then decoded as the verb's own input type, before its handler.
pub fn dispatch(verb: &VerbSpec, input: Value, caller: Option<Caller>) -> Result<Value, VerbError> {
    match (verb.access, caller) {
        (Access::Caller, None) => Err(VerbError::NoCaller),
        (Access::Open, _) | (Access::Caller, Some(_)) => (verb.invoke)(Checked(()), input),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verb::verbs;
    use std::cell::Cell;

    thread_local!(static RUNS: Cell<usize> = const { Cell::new(0) });

    /// The same row, with a body that only counts that it ran.
    fn counted(verb: VerbSpec) -> VerbSpec {
        VerbSpec {
            invoke: |_, _| {
                RUNS.set(RUNS.get() + 1);
                Ok(Value::Null)
            },
            ..verb
        }
    }

    /// Every registered verb, asked without a caller: refused, and not run.
    #[test]
    fn no_verb_runs_without_a_caller() {
        RUNS.set(0);
        let rows = verbs();
        assert!(rows.len() >= 12, "the table is empty or shrank");
        for verb in rows {
            let refused = Err(VerbError::NoCaller);
            // 0 is no verb's input: a row that got past the check says so.
            assert_eq!(dispatch(&verb, 0.into(), None), refused, "{}", verb.name);
            let probe = counted(verb);
            assert_eq!(dispatch(&probe, Value::Null, None), refused);
            assert_eq!(RUNS.replace(0), 0, "`{}` ran without a caller", verb.name);
            // The probe does count, so the zero above means something.
            for caller in [Caller::ProgramUser, Caller::UnprovenHttp] {
                assert!(dispatch(&probe, Value::Null, Some(caller)).is_ok());
                assert_eq!(RUNS.replace(0), 1, "`{}` did not run", verb.name);
            }
        }
    }

    /// Only a verb that answers whether the program is alive may be open, and
    /// this table has none: over HTTP that answer is `/healthz`, not a verb.
    #[test]
    fn no_registered_verb_is_open() {
        let rows = verbs();
        let open = rows.iter().filter(|v| v.access == Access::Open);
        let open: Vec<&str> = open.map(|v| v.name).collect();
        assert!(open.is_empty(), "open to anyone: {open:?}");
    }

    #[test]
    fn an_open_verb_runs_without_a_caller() {
        RUNS.set(0);
        let verb = verbs().into_iter().next().expect("verb table is non-empty");
        let open = VerbSpec {
            access: Access::Open,
            ..counted(verb)
        };
        assert_eq!(dispatch(&open, Value::Null, None), Ok(Value::Null));
        assert_eq!(RUNS.replace(0), 1);
    }

    #[test]
    fn every_verb_refuses_a_number_as_input() {
        for verb in verbs() {
            let got = dispatch(&verb, 0.into(), Some(Caller::ProgramUser));
            let Err(VerbError::InvalidInput(why)) = got else {
                panic!("`{}` took 0 as its input: {got:?}", verb.name);
            };
            assert!(why.starts_with("invalid params"), "{why}");
        }
    }

    /// The source files below `src`, by path, each read up to its inline test
    /// module. Files whose names start with `tests` are left out.
    fn sources() -> Vec<(String, String)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let (mut dirs, mut files) = (vec![root.clone()], Vec::new());
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if path.is_dir() {
                    dirs.push(path);
                } else if name.ends_with(".rs") && !name.starts_with("tests") {
                    let mut code = std::fs::read_to_string(&path).unwrap();
                    if let Some(end) = code.find("#[cfg(test)]\nmod tests {") {
                        code.truncate(end);
                    }
                    let at = path.strip_prefix(&root).unwrap().to_string_lossy();
                    files.push((at.into_owned(), code));
                }
            }
        }
        files
    }

    /// The handlers behind the verbs are ordinary types, so the compiler does
    /// not stop code from calling one directly. This test and the next read the
    /// source for the plain ways of doing it; neither stops code that sets out to
    /// avoid them.
    #[test]
    fn only_the_verb_table_calls_a_handler() {
        let calls = |code: &str| code.contains(".handle(") || code.contains("::handle(");
        let callers: Vec<String> = sources()
            .into_iter()
            .filter(|(_, code)| calls(code))
            .map(|(at, _)| at)
            .collect();
        assert_eq!(callers, ["verb/registry.rs"]);
    }

    fn verb_handler_name(name: &str) -> String {
        let pascal: String = name
            .split('-')
            .filter(|seg| !seg.is_empty())
            .map(|seg| {
                let mut chars = seg.chars();
                match chars.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            })
            .collect();
        format!("{pascal}Handler")
    }

    fn tracked_access_words() -> Vec<(String, Vec<&'static str>)> {
        let mut words = vec![
            ("Access::Open".to_string(), vec!["verb/access.rs"]),
            (
                "Caller::ProgramUser".to_string(),
                vec!["verb/cli.rs", "mcp/registry.rs"],
            ),
            (
                "Caller::UnprovenHttp".to_string(),
                vec!["verb/access.rs", "verb/http.rs"],
            ),
        ];
        for verb in verbs() {
            let homes = vec!["verb/registry.rs", "mcp/handlers", "mcp/mod.rs"];
            words.push((verb_handler_name(verb.name), homes));
        }
        words
    }

    fn scan_file_for_words(
        at: &str,
        code: &str,
        words: &[(String, Vec<&str>)],
        seen: &mut [bool],
        wrong: &mut Vec<String>,
    ) {
        let lines: Vec<&str> = code
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect();
        for (idx, (word, homes)) in words.iter().enumerate() {
            if !lines.iter().any(|l| l.contains(word.as_str())) {
                continue;
            }
            if homes.iter().any(|h| at.starts_with(h)) {
                seen[idx] = true;
            } else {
                wrong.push(format!("{at}: {word}"));
            }
        }
    }

    /// Outside comments and tests, four kinds of words stay in their files: the
    /// name of a verb's handler, so none is run through a registry of its own;
    /// `Access::Open`, so no changed row is stated open;
    /// `Caller::ProgramUser`, so HTTP does not claim the user of the program;
    /// and `Caller::UnprovenHttp`, so it is never extended beyond HTTP.
    #[test]
    fn handler_names_and_access_words_stay_in_their_files() {
        let words = tracked_access_words();
        let files = sources();
        assert!(
            !files.is_empty(),
            "sources() found no Rust files under src/"
        );
        let mut seen = vec![false; words.len()];
        let mut wrong = Vec::new();
        for (at, code) in &files {
            scan_file_for_words(at, code, &words, &mut seen, &mut wrong);
        }
        let missing: Vec<&str> = words
            .iter()
            .zip(seen.iter())
            .filter_map(|((w, _), &ok)| (!ok).then_some(w.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "tracked tokens never seen in home files: {missing:#?}"
        );
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn each_error_says_what_happened() {
        assert!(VerbError::NoCaller.to_string().contains("caller"));
        assert_eq!(VerbError::Failed("why".into()).to_string(), "why");
    }

    /// Stops compiling as soon as either type gets a `Default`: the marker
    /// below would then have two candidates.
    #[test]
    fn access_has_no_default() {
        trait NoDefault<Marker> {
            fn holds() {}
        }
        impl<T> NoDefault<()> for T {}
        impl<T: Default> NoDefault<u8> for T {}
        <Access as NoDefault<_>>::holds();
        <VerbSpec as NoDefault<_>>::holds();
    }
}

/// A verb that states its access compiles, and the same one without it does not.
///
/// ```
/// use forjar::verb::{Access, Effects, VerbSpec};
/// let _ = VerbSpec {
///     name: "x", description: "x", effects: Effects::ReadOnly, timeout_ms: 1,
///     input_schema: || 0.into(), output_schema: || 0.into(), invoke: |_, v| Ok(v),
///     access: Access::Caller,
/// };
/// ```
/// ```compile_fail,E0063
/// use forjar::verb::{Access, Effects, VerbSpec};
/// let _ = VerbSpec {
///     name: "x", description: "x", effects: Effects::ReadOnly, timeout_ms: 1,
///     input_schema: || 0.into(), output_schema: || 0.into(), invoke: |_, v| Ok(v),
/// };
/// ```
#[cfg(doctest)]
pub fn a_verb_without_access_does_not_compile() {}

/// Running a verb needs a proof, and a user of the library cannot make one.
///
/// ```
/// use forjar::verb::{find, Checked};
/// let _run: fn(Checked, _) -> _ = find("validate").unwrap().invoke;
/// ```
/// ```compile_fail,E0423
/// use forjar::verb::{find, Checked};
/// let _ = (find("validate").unwrap().invoke)(Checked(()), 0.into());
/// ```
#[cfg(doctest)]
pub fn calling_invoke_without_the_proof_does_not_compile() {}
