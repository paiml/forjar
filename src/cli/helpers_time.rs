//! Time and duration parsing helpers.

#[cfg(feature = "encryption")]
pub(crate) fn chrono_date() -> String {
    // Simple date without chrono dependency
    let output = std::process::Command::new("date").arg("+%Y-%m-%d").output();
    match output {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Err(_) => "unknown".to_string(),
    }
}

/// Compact timestamp for snapshot names (YYYYMMDD-HHMMSS).
pub(crate) fn chrono_now_compact() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // Simple Unix timestamp — good enough for unique naming
    format!("{now}")
}

/// Multiply a parsed duration value by its unit's seconds-per-unit, in seconds.
///
/// #28: returns `Err` on an unknown unit or on multiply overflow (instead of
/// panicking in debug / silently wrapping in release).
fn duration_unit_secs(num: u64, unit: char, raw: &str) -> Result<u64, String> {
    let per = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        'd' => 86400,
        _ => return Err(format!("unknown duration unit '{unit}'. Use s, m, h, or d")),
    };
    num.checked_mul(per)
        .ok_or_else(|| format!("duration overflow: {raw}"))
}

/// FJ-284: Parse a human duration string like "24h", "7d", "30m" into seconds.
pub(crate) fn parse_duration_secs(s: &str) -> Result<u64, String> {
    let s = s.trim();
    // #28: split off the trailing unit by char (not byte) so a multi-byte
    // trailing char (e.g. "5µ") cannot land mid-character and panic in split_at.
    let unit = s
        .chars()
        .last()
        .ok_or_else(|| format!("invalid duration: '{s}'"))?;
    let num_str = &s[..s.len() - unit.len_utf8()];
    let n: u64 = num_str
        .parse()
        .map_err(|_| format!("invalid duration number: '{num_str}'"))?;
    duration_unit_secs(n, unit, s)
}

pub(crate) fn parse_duration_string(s: &str) -> Result<u64, String> {
    let s = s.trim();
    // #28: use char-aware splitting + checked_mul; a multi-byte trailing char or
    // an enormous value yields the existing Err string rather than a panic/wrap.
    let unit = s
        .chars()
        .last()
        .ok_or_else(|| "empty duration string".to_string())?;
    let num_str = &s[..s.len() - unit.len_utf8()];
    let num: u64 = num_str
        .parse()
        .map_err(|_| format!("invalid duration: {s}"))?;
    duration_unit_secs(num, unit, s)
}

/// Estimate hours between two ISO-ish timestamp strings.
pub(crate) fn estimate_hours_between(start: &str, end: &str) -> f64 {
    // Simple extraction: parse "YYYY-MM-DDTHH:MM:SS" prefix
    let parse_secs = |s: &str| -> Option<i64> {
        if s.len() < 19 {
            return None;
        }
        let hours: i64 = s[11..13].parse().ok()?;
        let mins: i64 = s[14..16].parse().ok()?;
        let secs: i64 = s[17..19].parse().ok()?;
        let day: i64 = s[8..10].parse().ok()?;
        Some(day * 86400 + hours * 3600 + mins * 60 + secs)
    };
    match (parse_secs(start), parse_secs(end)) {
        (Some(s), Some(e)) => {
            let diff = (e - s).max(0) as f64;
            diff / 3600.0
        }
        _ => 1.0, // default 1 hour if unparseable
    }
}

#[cfg(test)]
mod duration_unit_tests {
    use super::duration_unit_secs;

    #[test]
    fn each_unit_scales_by_its_seconds_per_unit() {
        assert_eq!(duration_unit_secs(2, 'm', "2m"), Ok(120));
        assert_eq!(duration_unit_secs(5, 'm', "5m"), Ok(300));
        assert_eq!(duration_unit_secs(3, 'h', "3h"), Ok(10_800));
        assert_eq!(duration_unit_secs(7, 'h', "7h"), Ok(25_200));
        assert_eq!(duration_unit_secs(4, 'd', "4d"), Ok(345_600));
        assert_eq!(duration_unit_secs(9, 'd', "9d"), Ok(777_600));
        assert_eq!(duration_unit_secs(15, 's', "15s"), Ok(15));
        assert_eq!(duration_unit_secs(40, 's', "40s"), Ok(40));
    }

    #[test]
    fn unknown_or_uppercase_unit_is_refused_with_the_accepted_list() {
        for unit in ['w', 'M', 'D', ' '] {
            let err = duration_unit_secs(1, unit, "1x").unwrap_err();
            assert_eq!(
                err,
                format!("unknown duration unit '{unit}'. Use s, m, h, or d")
            );
        }
    }

    #[test]
    fn day_overflow_boundary_is_one_step_either_side() {
        let max_days = u64::MAX / 86_400;
        assert_eq!(
            duration_unit_secs(max_days, 'd', "x"),
            Ok(max_days * 86_400)
        );
        assert!(duration_unit_secs(max_days + 1, 'd', "x").is_err());
    }

    #[test]
    fn hour_overflow_boundary_is_one_step_either_side() {
        let max_hours = u64::MAX / 3_600;
        assert_eq!(
            duration_unit_secs(max_hours, 'h', "x"),
            Ok(max_hours * 3_600)
        );
        assert!(duration_unit_secs(max_hours + 1, 'h', "x").is_err());
    }

    #[test]
    fn overflow_error_names_the_raw_input() {
        let err = duration_unit_secs(u64::MAX, 'h', "huge").unwrap_err();
        assert_eq!(err, "duration overflow: huge");
    }
}
