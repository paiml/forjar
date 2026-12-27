//! `forjar image comply`: do the pinned versions run on this computer (#1556).
//!
//! The answer comes from the program: the check script of the resource runs it
//! with `--version`. A package database can name a version that is gone from the
//! disk, so a pin that is only recorded there has no verdict here.

use super::check::localhost_machine;
use super::commands::ImageComplyArgs;
use super::comply::{config_of, on_this_computer, report, Judged};
use crate::core::error::ForjarError;
use crate::core::types::{ForjarConfig, Resource, ResourceType};
use crate::core::verdict::Verdict;
use crate::core::{codegen, resolver};
use crate::tripwire::drift::version_pin::{declared_pin, Pin};

/// Does the config ask for a certain version of this program?
fn is_pinned(r: &Resource) -> bool {
    let pinned = match r.resource_type {
        ResourceType::GithubRelease => declared_pin(r) != Pin::Latest,
        ResourceType::Package => r.version.as_deref().is_some_and(|v| v != "latest"),
        _ => false,
    };
    pinned && r.state.as_deref() != Some("absent")
}

/// Why running the program can not answer for this pin.
fn not_asked(r: &Resource) -> Option<String> {
    if let (ResourceType::GithubRelease, Pin::Unversioned(tag)) =
        (&r.resource_type, declared_pin(r))
    {
        return Some(format!("tag `{tag}` names no version"));
    }
    let provider = r.provider.as_deref().unwrap_or("apt");
    let recorded = r.resource_type == ResourceType::Package && provider != "cargo";
    recorded.then(|| format!("provider {provider}: the version is not asked of the program"))
}

fn ask(config: &ForjarConfig, resource: &Resource) -> (Verdict, Vec<String>) {
    let no = |why: String| (Verdict::NoVerdict, vec![why]);
    let resolved = resolver::resolve_resource_templates(resource, &config.params, &config.machines);
    let resolved = match resolved {
        Ok(r) => r,
        Err(e) => return no(e),
    };
    if let Some(why) = not_asked(&resolved) {
        return no(why);
    }
    let script = match codegen::check_script(&resolved) {
        Ok(s) => s,
        Err(e) => return no(e),
    };
    match crate::transport::exec_script(&localhost_machine(), &script) {
        Ok(out) if out.exit_code == 0 => (Verdict::Pass, Vec::new()),
        Ok(out) if out.exit_code == 1 => (Verdict::Fail, answer(resolved, &out.stdout)),
        Ok(out) => no(format!("the check exited {}", out.exit_code)),
        Err(e) => no(e),
    }
}

/// What was pinned, and the lines the check printed.
fn answer(resource: Resource, stdout: &str) -> Vec<String> {
    let pin = resource.version.or(resource.tag).unwrap_or_default();
    let lines = stdout.lines().map(str::to_string);
    std::iter::once(format!("pinned: {pin}"))
        .chain(lines)
        .collect()
}

pub(crate) fn cmd_image_comply(args: &ImageComplyArgs) -> Result<(), ForjarError> {
    let config = config_of(&args.file)?;
    let pinned = on_this_computer(&config, args.machine.as_deref(), is_pinned)?;
    if pinned.is_empty() {
        let why = "no verdict: the config pins no version for this computer";
        return Err(ForjarError::partial(why));
    }
    let rows = pinned.into_iter().map(|(id, resource)| {
        let (verdict, findings) = ask(&config, resource);
        Judged {
            rule: id.clone(),
            verdict,
            findings,
        }
    });
    report(&args.file, args.format, &rows.collect::<Vec<_>>(), &[])
}
