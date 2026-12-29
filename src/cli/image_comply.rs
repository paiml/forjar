//! `forjar image comply`: do the pinned versions run on this computer (#1556).
//!
//! The answer comes from the program: the check script of the resource runs it
//! with `--version`. A package database can name a version that is gone from the
//! disk, so a pin that is only recorded there has no verdict here.

use super::check::localhost_machine;
use super::commands::ImageComplyArgs;
use super::comply::{config_of, on_this_computer, report, Judged};
use crate::core::codegen;
use crate::core::error::ForjarError;
use crate::core::types::{Resource, ResourceType};
use crate::tripwire::drift::version_pin::{declared_pin, Pin};

/// Does the config ask for a certain version of this program?
fn is_pinned(r: &Resource) -> bool {
    match r.resource_type {
        ResourceType::GithubRelease => declared_pin(r) != Pin::Latest,
        ResourceType::Package => r.version.as_deref().is_some_and(|v| v != "latest"),
        _ => false,
    }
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

fn ask(id: &str, resource: &Resource) -> Judged {
    if let Some(why) = not_asked(resource) {
        return Judged::unknown(id, why);
    }
    match codegen::check_script(resource) {
        Ok(script) => ask_with(id, resource, &script),
        Err(e) => Judged::unknown(id, e),
    }
}

/// The verdict of the check `script`, run on this computer.
fn ask_with(id: &str, resource: &Resource, script: &str) -> Judged {
    match crate::transport::exec_script(&localhost_machine(), script) {
        Ok(out) => said(id, resource, out.exit_code, &out.stdout),
        Err(e) => Judged::unknown(id, e),
    }
}

/// The verdict on what the check of `resource` said.
fn said(id: &str, resource: &Resource, exit: i32, stdout: &str) -> Judged {
    match exit {
        0 => Judged::found(id, Vec::new()),
        1 => Judged::found(id, answer(resource, stdout)),
        other => Judged::unknown(id, format!("the check exited {other}")),
    }
}

/// What was pinned, and the lines the check printed.
fn answer(resource: &Resource, stdout: &str) -> Vec<String> {
    let pin = resource.version.as_deref().or(resource.tag.as_deref());
    let lines = stdout.lines().map(str::to_string);
    std::iter::once(format!("pinned: {}", pin.unwrap_or("-")))
        .chain(lines)
        .collect()
}

pub(crate) fn cmd_image_comply(args: &ImageComplyArgs) -> Result<(), ForjarError> {
    let config = config_of(&args.file)?;
    let rows = match on_this_computer(&config, args.machine.as_deref(), is_pinned) {
        Err(no) => vec![no],
        Ok(pinned) if pinned.is_empty() => {
            let why = "the config pins no version for this computer".to_string();
            vec![Judged::unknown("pins", why)]
        }
        Ok(pinned) => pinned.iter().map(|(id, r)| ask(id, r)).collect(),
    };
    report(&args.file, args.format, &rows, &[])
}
