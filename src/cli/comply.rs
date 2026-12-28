//! `forjar comply`: every `validate --check-*` flag as a rule, in one pass (#1555).
//!
//! The rules are read from the live arguments of `validate`, so a new flag is a
//! rule at once. Each runs in a process of its own and is judged by what it
//! found: see `comply_judge`.

use super::commands::{ComplyConfigArgs, PrintFormat, ValidateArgs};
use crate::core::comply_judge::{judge, REPORTS};
use crate::core::error::ForjarError;
use crate::core::resolver::resolve_resource_templates;
use crate::core::types::{ForjarConfig, Resource};
use crate::core::verdict::Verdict;
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Stdio};

/// Flags without `check-` in the name that give a verdict on the config, too.
const OTHER_RULES: &[&str] = &["exhaustive", "strict-deps"];

/// A rule, and the flag of `validate` that runs it, with its value if it has one.
struct Rule {
    name: String,
    flag: String,
    takes_value: bool,
}

pub(super) struct Judged {
    pub rule: String,
    pub verdict: Verdict,
    pub findings: Vec<String>,
}

impl Judged {
    /// A rule that was measured: it fails when something was found.
    pub fn found(rule: &str, findings: Vec<String>) -> Self {
        let verdict = [Verdict::Pass, Verdict::Fail][usize::from(!findings.is_empty())];
        let rule = rule.to_string();
        Self {
            rule,
            verdict,
            findings,
        }
    }

    /// A rule that could not be measured, and why.
    pub fn unknown(rule: &str, why: String) -> Self {
        let (rule, verdict) = (rule.to_string(), Verdict::NoVerdict);
        Self {
            rule,
            verdict,
            findings: vec![why],
        }
    }
}

fn rules() -> Vec<Rule> {
    let cmd = <ValidateArgs as clap::Args>::augment_args(clap::Command::new("validate"));
    let flags = cmd.get_arguments().filter_map(|a| {
        let flag = a.get_long()?;
        let name = flag.strip_prefix("check-");
        let name = name.or_else(|| OTHER_RULES.contains(&flag).then_some(flag))?;
        Some(Rule {
            name: name.to_string(),
            flag: format!("--{flag}"),
            takes_value: a.get_action().takes_values(),
        })
    });
    flags.collect()
}

/// Why a rule is left out unless it is asked for by name.
fn left_out(rule: &Rule) -> Option<&'static str> {
    if REPORTS.contains(&rule.name.as_str()) {
        Some("prints scores, no verdict")
    } else if rule.name == "connectivity" {
        Some("connects to the machines")
    } else {
        rule.takes_value.then_some("needs a value")
    }
}

/// The rule somebody named, or why it can not be judged.
fn asked(all: &[Rule], word: &str) -> Result<Rule, ForjarError> {
    let (name, value) = word
        .split_once('=')
        .map_or((word, None), |(n, v)| (n, Some(v)));
    let no = |why: &str| Err(ForjarError::partial(format!("rule `{name}`: {why}")));
    let Some(rule) = all.iter().find(|r| r.name == name) else {
        return no("there is no such rule; `forjar comply --format json` lists them");
    };
    if name == "connectivity" {
        return no("it connects to the machines; run `forjar validate --check-connectivity`");
    }
    if REPORTS.contains(&name) {
        return no("it prints no findings to judge; run `forjar validate` with its flag");
    }
    match (rule.takes_value, value) {
        (true, None) => no("needs a value: --rule NAME=VALUE"),
        (false, Some(_)) => no("takes no value"),
        (takes_value, value) => Ok(Rule {
            name: name.to_string(),
            flag: value.map_or(rule.flag.clone(), |v| format!("{}={v}", rule.flag)),
            takes_value,
        }),
    }
}

fn run(exe: &Path, file: &Path, rule: &Rule) -> Judged {
    // One argument, so that a name that starts with a hyphen is no flag.
    let mut named = std::ffi::OsString::from("--file=");
    named.push(file);
    let mut cmd = Command::new(exe);
    cmd.args(["validate", "--json", &rule.flag]).arg(named);
    let (verdict, findings) = match cmd.stdin(Stdio::null()).output() {
        Ok(out) => {
            let printed = String::from_utf8_lossy(&out.stdout);
            judge(&rule.name, out.status.code(), &printed)
        }
        Err(e) => return Judged::unknown(&rule.name, format!("did not start: {e}")),
    };
    let rule = rule.name.clone();
    Judged {
        rule,
        verdict,
        findings,
    }
}

/// Run the rules on up to eight threads and keep their order.
fn run_all(exe: &Path, file: &Path, rules: &[Rule]) -> Vec<Judged> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let share = rules.len().div_ceil(cores.min(8)).max(1);
    let some = |part: &[Rule]| -> Vec<_> { part.iter().map(|r| run(exe, file, r)).collect() };
    std::thread::scope(|s| {
        let parts = rules.chunks(share).map(|p| s.spawn(move || some(p)));
        let parts: Vec<_> = parts.collect();
        let done = parts.into_iter().map(|p| p.join());
        done.flat_map(|p| p.expect("a rule thread panicked"))
            .collect()
    })
}

/// A rule that was left out, and why. The output names it.
type Skipped = (String, &'static str);

fn print_text(judged: &[Judged], skipped: &[Skipped], summary: &str) {
    for j in judged.iter().filter(|j| j.verdict != Verdict::Pass) {
        println!("{} {}", j.verdict.name().to_uppercase(), j.rule);
        for finding in &j.findings {
            println!("  {finding}");
        }
    }
    for (rule, why) in skipped {
        println!("not judged: {rule} ({why})");
    }
    println!("{summary}");
}

fn document(file: &Path, all: Verdict, judged: &[Judged], skipped: &[Skipped]) -> Value {
    let row =
        |j: &Judged| json!({"rule": j.rule, "verdict": j.verdict.name(), "findings": j.findings});
    let skip = |(rule, why): &Skipped| json!({"rule": rule, "why": why});
    json!({
        "file": file.display().to_string(),
        "verdict": all.name(),
        "rules": judged.iter().map(row).collect::<Vec<_>>(),
        "not_judged": skipped.iter().map(skip).collect::<Vec<_>>(),
    })
}

/// Print the verdicts and exit with the strongest one.
pub(super) fn report(
    file: &Path,
    format: PrintFormat,
    judged: &[Judged],
    skipped: &[Skipped],
) -> Result<(), ForjarError> {
    let all = Verdict::of_all(judged.iter().map(|j| j.verdict));
    let count = |v| judged.iter().filter(|j| j.verdict == v).count();
    let summary = format!(
        "{}: {} rule(s): {} pass, {} fail, {} without a verdict; {} not judged",
        all.name(),
        judged.len(),
        count(Verdict::Pass),
        count(Verdict::Fail),
        judged.len() - count(Verdict::Pass) - count(Verdict::Fail),
        skipped.len()
    );
    match format {
        PrintFormat::Text => print_text(judged, skipped, &summary),
        PrintFormat::Json => println!("{:#}", document(file, all, judged, skipped)),
    }
    all.into_result(summary)
}

/// The config, or no verdict when it is not valid.
pub(super) fn config_of(file: &Path) -> Result<ForjarConfig, ForjarError> {
    crate::core::parser::parse_and_validate(file)
        .map_err(|e| ForjarError::partial(format!("no verdict, the config is not valid: {e}")))
}

/// The wanted resources of this computer, with their templates resolved. The
/// config does not say which of its machines that is, so when several have such
/// a resource it has to be named. What is `absent` asks for nothing.
pub(super) fn on_this_computer(
    config: &ForjarConfig,
    machine: Option<&str>,
    wanted: impl Fn(&Resource) -> bool,
) -> Result<Vec<(String, Resource)>, Judged> {
    known(config, machine)?;
    let (mut mine, mut on) = (Vec::new(), std::collections::BTreeSet::new());
    for (id, raw) in &config.resources {
        let ready = resolve_resource_templates(raw, &config.params, &config.machines);
        let r = ready.as_ref().unwrap_or(raw);
        if !declared_for(r, machine) || !wanted(r) {
            continue;
        }
        on.extend(r.machine.iter().map(str::to_string));
        match ready {
            Ok(r) => mine.push((id.clone(), r)),
            Err(e) => return Err(Judged::unknown(id, e)),
        }
    }
    if machine.is_none() && on.len() > 1 {
        let why = "the config asks this of several machines; name this one with -m";
        return Err(no_computer(why.to_string()));
    }
    Ok(mine)
}

fn no_computer(why: String) -> Judged {
    Judged::unknown("this-computer", why)
}

/// A machine that is named has to be in the config.
fn known(config: &ForjarConfig, machine: Option<&str>) -> Result<(), Judged> {
    match machine.filter(|m| !config.machines.contains_key(*m)) {
        Some(name) => Err(no_computer(format!("the config has no machine `{name}`"))),
        None => Ok(()),
    }
}

/// Is `r` to be there, on `machine` where one is named?
fn declared_for(r: &Resource, machine: Option<&str>) -> bool {
    r.state.as_deref() != Some("absent") && machine.is_none_or(|m| r.machine.iter().any(|x| x == m))
}

pub(crate) fn cmd_comply(args: &ComplyConfigArgs) -> Result<(), ForjarError> {
    let file = args.file.as_path();
    config_of(file)?;
    let rules = rules();
    let named: Result<Vec<Rule>, _> = args.rule.iter().map(|w| asked(&rules, w)).collect();
    let (mut chosen, mut skipped) = (named?, Vec::new());
    if args.rule.is_empty() {
        let why = |r: &Rule| Some((r.name.clone(), left_out(r)?));
        skipped = rules.iter().filter_map(why).collect();
        chosen = rules
            .into_iter()
            .filter(|r| left_out(r).is_none())
            .collect();
    }
    let exe = std::env::current_exe().map_err(|e| {
        ForjarError::partial(format!("no verdict, forjar can not find itself: {e}"))
    })?;
    let judged = run_all(&exe, file, &chosen);
    report(file, args.format, &judged, &skipped)
}
