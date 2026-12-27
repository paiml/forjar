//! `forjar comply`: every `validate --check-*` flag as a rule, in one pass (#1555).
//!
//! The rules are read from the live arguments of `validate`, so a new flag is a
//! rule at once. Each runs in a process of its own and is judged by what it
//! found: see `comply_judge`.

use super::commands::{ComplyConfigArgs, PrintFormat, ValidateArgs};
use super::comply_judge::{judge, REPORTS};
use crate::core::error::ForjarError;
use crate::core::types::{ForjarConfig, Resource};
use crate::core::verdict::Verdict;
use serde_json::{json, Value};
use std::path::Path;
use std::process::{Command, Stdio};

/// Flags without `check-` in the name that give a verdict on the config, too.
const OTHER_RULES: &[&str] = &["exhaustive", "strict-deps"];

struct Rule {
    name: String,
    flag: String,
    takes_value: bool,
}

/// One rule to run, with its value if it needs one.
struct Job {
    name: String,
    flag: String,
}

pub(super) struct Judged {
    pub rule: String,
    pub verdict: Verdict,
    pub findings: Vec<String>,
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
fn asked(all: &[Rule], word: &str) -> Result<Job, ForjarError> {
    let (name, value) = word
        .split_once('=')
        .map_or((word, None), |(n, v)| (n, Some(v)));
    let no = |why: &str| Err(ForjarError::partial(format!("rule `{name}`: {why}")));
    let Some(rule) = all.iter().find(|r| r.name == name) else {
        return no("there is no such rule; `forjar comply --format json` lists them");
    };
    if REPORTS.contains(&name) || name == "connectivity" {
        return no("it prints no findings to judge; run `forjar validate` with its flag");
    }
    match (rule.takes_value, value) {
        (true, None) => no("needs a value: --rule NAME=VALUE"),
        (false, Some(_)) => no("takes no value"),
        (_, value) => Ok(Job {
            name: name.to_string(),
            flag: value.map_or(rule.flag.clone(), |v| format!("{}={v}", rule.flag)),
        }),
    }
}

fn run(exe: &Path, file: &Path, job: &Job) -> Judged {
    let mut cmd = Command::new(exe);
    cmd.args(["validate", "--json", &job.flag, "--file"])
        .arg(file);
    let (verdict, findings) = match cmd.stdin(Stdio::null()).output() {
        Ok(out) => judge(
            &job.name,
            out.status.code(),
            &String::from_utf8_lossy(&out.stdout),
        ),
        Err(e) => (Verdict::NoVerdict, vec![format!("did not start: {e}")]),
    };
    Judged {
        rule: job.name.clone(),
        verdict,
        findings,
    }
}

/// Run the jobs on up to eight threads and keep their order.
fn run_all(exe: &Path, file: &Path, jobs: &[Job]) -> Vec<Judged> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let share = jobs.len().div_ceil(cores.min(8)).max(1);
    std::thread::scope(|s| {
        let one = |part: &'_ [Job]| part.iter().map(|j| run(exe, file, j)).collect::<Vec<_>>();
        let parts: Vec<_> = jobs
            .chunks(share)
            .map(|p| s.spawn(move || one(p)))
            .collect();
        let done = parts
            .into_iter()
            .flat_map(|p| p.join().expect("a rule thread panicked"));
        done.collect()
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
        "file": file,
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

/// The wanted resources of this computer. The config does not say which of its
/// machines that is, so when several have such a resource it has to be named.
pub(super) fn on_this_computer<'a>(
    config: &'a ForjarConfig,
    machine: Option<&str>,
    wanted: impl Fn(&Resource) -> bool,
) -> Result<Vec<(&'a String, &'a Resource)>, ForjarError> {
    let no = |why: String| Err(ForjarError::partial(format!("no verdict: {why}")));
    if let Some(name) = machine.filter(|m| !config.machines.contains_key(*m)) {
        return no(format!("the config has no machine `{name}`"));
    }
    let here = |r: &Resource| machine.is_none_or(|m| r.machine.iter().any(|x| x == m));
    let all = config.resources.iter();
    let mine: Vec<_> = all.filter(|(_, r)| wanted(r) && here(r)).collect();
    let on: std::collections::BTreeSet<_> =
        mine.iter().flat_map(|(_, r)| r.machine.iter()).collect();
    if machine.is_none() && on.len() > 1 {
        return no("the config asks this of several machines; name this one with -m".to_string());
    }
    Ok(mine)
}

pub(crate) fn cmd_comply(args: &ComplyConfigArgs) -> Result<(), ForjarError> {
    let file = args.file.as_path();
    config_of(file)?;
    let rules = rules();
    let named: Result<Vec<Job>, _> = args.rule.iter().map(|w| asked(&rules, w)).collect();
    let (mut jobs, mut skipped) = (named?, Vec::new());
    if args.rule.is_empty() {
        let (out, kept): (Vec<_>, Vec<_>) = rules.iter().partition(|r| left_out(r).is_some());
        let job = |r: &&Rule| Job {
            name: r.name.clone(),
            flag: r.flag.clone(),
        };
        jobs = kept.iter().map(job).collect();
        let why = |r: &Rule| Some((r.name.clone(), left_out(r)?));
        skipped = out.into_iter().filter_map(why).collect();
    }
    let exe = std::env::current_exe().map_err(|e| {
        ForjarError::partial(format!("no verdict, forjar can not find itself: {e}"))
    })?;
    let judged = run_all(&exe, file, &jobs);
    report(file, args.format, &judged, &skipped)
}
