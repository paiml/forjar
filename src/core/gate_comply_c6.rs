//! `gate comply` rule C6 (forjar#1977): host tool digests equal the repo pins.
//! Pure: it compares two maps of tool name to digest and never reads the host.

use std::collections::BTreeMap;

use crate::core::error::ForjarError;

/// C6: every pinned tool is on the host with exactly its pinned digest. Pins
/// are checked in key order and the first offender is named. Unpinned host
/// tools are ignored. No pins at all fails closed.
pub fn check_c6(
    pins: &BTreeMap<String, String>,
    host: &BTreeMap<String, String>,
) -> Result<(), ForjarError> {
    if pins.is_empty() {
        return Err(ForjarError::validation("C6: no tool pins".to_string()));
    }
    for (tool, pin) in pins {
        let msg = match host.get(tool) {
            None => format!("C6: {tool} is missing on the host"),
            Some(digest) if digest != pin => format!("C6: {tool} host digest differs from the pin"),
            Some(_) => continue,
        };
        return Err(ForjarError::validation(msg));
    }
    Ok(())
}
