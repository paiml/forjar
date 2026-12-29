use crate::core::types;
use std::collections::HashMap;
use std::path::Path;

/// Find mount point conflicts (overlapping paths).
pub(super) fn find_mount_conflicts(mount_paths: &[(String, String)]) -> Vec<(String, String)> {
    let mut conflicts: Vec<(String, String)> = Vec::new();
    for i in 0..mount_paths.len() {
        for j in (i + 1)..mount_paths.len() {
            let (ref n1, ref p1) = mount_paths[i];
            let (ref n2, ref p2) = mount_paths[j];
            if p1 == p2 || p1.starts_with(&format!("{p2}/")) || p2.starts_with(&format!("{p1}/")) {
                conflicts.push((n1.clone(), n2.clone()));
            }
        }
    }
    conflicts
}

/// One comma-separated token of a cron field, with any `/step` suffix already
/// stripped: a wildcard, an `a-b` range inside `min..=max`, or a plain number
/// inside `min..=max`.
fn is_valid_cron_token(token: &str, min: u32, max: u32) -> bool {
    if token == "*" {
        return true;
    }
    if let Some((a, b)) = token.split_once('-') {
        let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) else {
            return false;
        };
        return a >= min && b <= max && a <= b;
    }
    matches!(token.parse::<u32>(), Ok(v) if v >= min && v <= max)
}

/// Validate a cron field token against min/max range.
fn validate_cron_field(field: &str, min: u32, max: u32) -> bool {
    field.split(',').all(|part| {
        // Only the base token is range-checked; the `/step` suffix is not.
        is_valid_cron_token(part.split('/').next().unwrap_or(part), min, max)
    })
}

/// FJ-731: Validate cron schedule expressions in resources.
pub(crate) fn cmd_validate_check_cron_syntax(file: &Path, json: bool) -> Result<(), String> {
    let content = std::fs::read_to_string(file).map_err(|e| format!("Read error: {e}"))?;
    let config: types::ForjarConfig =
        serde_yaml_ng::from_str(&content).map_err(|e| format!("Parse error: {e}"))?;

    let mut issues: Vec<(String, String)> = Vec::new();
    for (name, resource) in &config.resources {
        if let Some(ref sched) = resource.schedule {
            let parts: Vec<&str> = sched.split_whitespace().collect();
            if parts.len() != 5 {
                issues.push((
                    name.clone(),
                    format!("Expected 5 fields, got {}", parts.len()),
                ));
                continue;
            }
            let ranges = [(0u32, 59u32), (0, 23), (1, 31), (1, 12), (0, 6)];
            let labels = ["minute", "hour", "day-of-month", "month", "day-of-week"];
            for (i, (min, max)) in ranges.iter().enumerate() {
                if !validate_cron_field(parts[i], *min, *max) {
                    issues.push((
                        name.clone(),
                        format!("Invalid {} field: '{}'", labels[i], parts[i]),
                    ));
                }
            }
        }
    }

    print_cron_syntax(&issues, json);
    Ok(())
}

fn print_cron_syntax(issues: &[(String, String)], json: bool) {
    if json {
        let entries: Vec<String> = issues
            .iter()
            .map(|(n, m)| format!("{{\"resource\":\"{n}\",\"issue\":\"{m}\"}}"))
            .collect();
        println!("{{\"cron_issues\":[{}]}}", entries.join(","));
    } else if issues.is_empty() {
        println!("All cron schedules are valid.");
    } else {
        println!("Cron syntax issues ({}):", issues.len());
        for (name, msg) in issues {
            println!("  {name} — {msg}");
        }
    }
}

/// Extract env var names from {{env.VAR}} references in text.
fn extract_env_refs(content: &str) -> Vec<String> {
    let mut refs = Vec::new();
    let marker = "{{env.";
    let mut pos = 0;
    while let Some(start) = content[pos..].find(marker) {
        let var_start = pos + start + marker.len();
        if let Some(end) = content[var_start..].find("}}") {
            let var = &content[var_start..var_start + end];
            if var.chars().all(|c| c.is_alphanumeric() || c == '_')
                && !refs.contains(&var.to_string())
            {
                refs.push(var.to_string());
            }
        }
        pos = var_start;
    }
    refs
}

/// FJ-741: Verify all {{env.*}} references have matching environment variables.
pub(crate) fn cmd_validate_check_env_refs(file: &Path, json: bool) -> Result<(), String> {
    let content = std::fs::read_to_string(file).map_err(|e| format!("Read error: {e}"))?;
    let refs = extract_env_refs(&content);
    let missing: Vec<&String> = refs.iter().filter(|v| std::env::var(v).is_err()).collect();
    if json {
        let items: Vec<String> = missing.iter().map(|v| format!("\"{v}\"")).collect();
        println!("{{\"missing_env_refs\":[{}]}}", items.join(","));
    } else if missing.is_empty() {
        println!("All env references are satisfied.");
    } else {
        println!("Missing env vars ({}):", missing.len());
        for var in &missing {
            println!("  {var}");
        }
    }
    Ok(())
}

/// FJ-745: Enforce resource naming pattern (kebab-case check or prefix match).
pub(crate) fn cmd_validate_check_resource_names(
    file: &Path,
    json: bool,
    pattern: &str,
) -> Result<(), String> {
    let content = std::fs::read_to_string(file).map_err(|e| format!("Read error: {e}"))?;
    let config: types::ForjarConfig =
        serde_yaml_ng::from_str(&content).map_err(|e| format!("Parse error: {e}"))?;
    let violations = find_naming_violations(&config, pattern);
    if json {
        let items: Vec<String> = violations.iter().map(|n| format!("\"{n}\"")).collect();
        println!("{{\"naming_violations\":[{}]}}", items.join(","));
    } else if violations.is_empty() {
        println!("All resource names match pattern: {pattern}");
    } else {
        println!("Resource naming violations ({}):", violations.len());
        for name in &violations {
            println!("  {name} — does not match '{pattern}'");
        }
    }
    Ok(())
}

/// Check resource names against a pattern (prefix match or kebab-case).
fn find_naming_violations(config: &types::ForjarConfig, pattern: &str) -> Vec<String> {
    let mut violations: Vec<String> = Vec::new();
    for name in config.resources.keys() {
        let matches = if pattern == "kebab-case" {
            name.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        } else {
            name.starts_with(pattern)
        };
        if !matches {
            violations.push(name.clone());
        }
    }
    violations.sort();
    violations
}

/// FJ-749: Warn if resource count exceeds threshold per machine.
pub(crate) fn cmd_validate_check_resource_count(
    file: &Path,
    json: bool,
    limit: usize,
) -> Result<(), String> {
    let content = std::fs::read_to_string(file).map_err(|e| format!("Read error: {e}"))?;
    let config: types::ForjarConfig =
        serde_yaml_ng::from_str(&content).map_err(|e| format!("Parse error: {e}"))?;
    let counts = count_resources_per_machine(&config);
    let over: Vec<(&String, &usize)> = counts.iter().filter(|(_, c)| **c > limit).collect();
    if json {
        let items: Vec<String> = over
            .iter()
            .map(|(m, c)| format!("{{\"machine\":\"{m}\",\"count\":{c},\"limit\":{limit}}}"))
            .collect();
        println!("{{\"resource_count_violations\":[{}]}}", items.join(","));
    } else if over.is_empty() {
        println!("All machines within resource limit ({limit}).");
    } else {
        println!("Resource count violations (limit: {limit}):");
        for (m, c) in &over {
            println!("  {} — {} resources (over by {})", m, c, *c - limit);
        }
    }
    Ok(())
}

/// Count resources targeting each machine.
fn count_resources_per_machine(config: &types::ForjarConfig) -> HashMap<String, usize> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for resource in config.resources.values() {
        for m in resource.machine.iter() {
            *counts.entry(m.to_owned()).or_default() += 1;
        }
    }
    counts
}

/// FJ-753: Detect duplicate file paths across resources on same machine.
pub(crate) fn cmd_validate_check_duplicate_paths(file: &Path, json: bool) -> Result<(), String> {
    let content = std::fs::read_to_string(file).map_err(|e| format!("Read error: {e}"))?;
    let config: types::ForjarConfig =
        serde_yaml_ng::from_str(&content).map_err(|e| format!("Parse error: {e}"))?;
    let dupes = find_duplicate_paths(&config);
    if json {
        let items: Vec<String> = dupes
            .iter()
            .map(|(p, names)| format!("{{\"path\":\"{p}\",\"resources\":{names:?}}}"))
            .collect();
        println!("{{\"duplicate_paths\":[{}]}}", items.join(","));
    } else if dupes.is_empty() {
        println!("No duplicate file paths detected.");
    } else {
        println!("Duplicate paths ({}):", dupes.len());
        for (path, names) in &dupes {
            println!("  {} — {}", path, names.join(", "));
        }
        return Err(format!("{} duplicate path(s)", dupes.len()));
    }
    Ok(())
}

/// Find paths claimed by multiple resources.
fn find_duplicate_paths(config: &types::ForjarConfig) -> Vec<(String, Vec<String>)> {
    let mut path_map: HashMap<String, Vec<String>> = HashMap::new();
    for (name, resource) in &config.resources {
        if let Some(ref p) = resource.path {
            path_map.entry(p.clone()).or_default().push(name.clone());
        }
    }
    let mut dupes: Vec<(String, Vec<String>)> =
        path_map.into_iter().filter(|(_, v)| v.len() > 1).collect();
    dupes.sort_by(|a, b| a.0.cmp(&b.0));
    dupes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_token_wildcard_and_plain_number_respect_bounds() {
        assert!(is_valid_cron_token("*", 0, 59));
        assert!(is_valid_cron_token("*", 1, 12));
        assert!(is_valid_cron_token("0", 0, 59));
        assert!(is_valid_cron_token("59", 0, 59));
        assert!(!is_valid_cron_token("60", 0, 59));
        assert!(!is_valid_cron_token("0", 1, 31));
    }

    #[test]
    fn cron_token_non_numeric_and_broken_range_are_refused() {
        assert!(!is_valid_cron_token("mon", 0, 6));
        assert!(!is_valid_cron_token("-1", 0, 59));
        assert!(!is_valid_cron_token("a-5", 0, 59));
        assert!(!is_valid_cron_token("1-", 0, 59));
        assert!(!is_valid_cron_token("", 0, 59));
    }

    #[test]
    fn cron_token_range_must_be_ordered_and_in_bounds() {
        assert!(is_valid_cron_token("5-5", 0, 59));
        assert!(is_valid_cron_token("1-5", 1, 12));
        assert!(!is_valid_cron_token("5-1", 0, 59));
        assert!(!is_valid_cron_token("0-60", 0, 59));
        assert!(!is_valid_cron_token("0-5", 1, 31));
    }

    #[test]
    fn cron_field_checks_every_comma_part_and_ignores_step() {
        assert!(validate_cron_field("1,5,10", 0, 59));
        assert!(!validate_cron_field("1,60", 0, 59));
        assert!(validate_cron_field("*/15", 0, 59));
        assert!(validate_cron_field("0-30/5", 0, 59));
        assert!(!validate_cron_field("0-30/5,99/2", 0, 59));
    }
}
