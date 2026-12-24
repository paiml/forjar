//! The words of a sentence about a main: how long, and which checks failed.

use crate::feed::secret_text;
use provable_contracts_macros::contract;

/// The most characters of a job's name that are told.
const JOB: usize = 60;

/// `secs` in the two largest of minutes, hours and days; never seconds.
pub fn duration(secs: u64) -> String {
    let minutes = secs / 60;
    match minutes {
        0..=59 => format!("{minutes}m"),
        60..=1439 => format!("{}h {}m", minutes / 60, minutes % 60),
        _ => format!("{}d {}h", minutes / 1440, minutes % 1440 / 60),
    }
}

/// Whether `c` is not seen or turns the text around it: a control or format character, a line
/// or paragraph separator, or a filler.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}'
            | '\u{890}'..='\u{891}' | '\u{8e2}' | '\u{115f}'..='\u{1160}' | '\u{180e}'
            | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{fff9}'..='\u{fffb}' | '\u{110bd}'
            | '\u{110cd}' | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}' | '\u{e0000}'..='\u{e007f}')
}

/// The first failed job and the count of the others, as `: name +n`; nothing for no job. A
/// name that the feed would refuse is withheld, so that the feed still parses.
#[contract("live-board-v1", equation = "github_checks")]
pub fn failing(jobs: &[String]) -> String {
    let Some((first, rest)) = jobs.split_first() else {
        return String::new();
    };
    let printed = |c: char| if hidden(c) { '\u{fffd}' } else { c };
    let clean: String = first.chars().map(printed).take(JOB).collect();
    // Replacing a character can complete an address, so both forms are looked at.
    let name = if secret_text(first) || secret_text(&clean) {
        "(name withheld)".to_string()
    } else {
        clean
    };
    match rest.len() {
        0 => format!(": {name}"),
        n => format!(": {name} +{n}"),
    }
}
