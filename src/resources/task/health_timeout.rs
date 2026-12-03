//! #1450 / #1570: parse a service `health_check.timeout` into whole seconds.
//!
//! Accepts a non-negative decimal number followed by one unit: `s`, `m` or `h`
//! (`5s`, `1.5s`, `30.0s`, `2m`, `0.5h`). A fractional result is rounded UP to
//! whole seconds, so `1.5s` waits 2 seconds and never less than the author
//! asked for. Every other input is an error, never a silent default: no unit,
//! an unknown unit, a non-numeric or negative value, a zero value, a missing
//! integer part (`.5s`), and a value that overflows `u64` seconds.

use crate::core::error::ForjarError;

/// Seconds for a `health_check.timeout` string, or a validation error naming the problem.
pub(crate) fn parse_health_timeout(t: &str) -> Result<u64, ForjarError> {
    let unit = *t.as_bytes().last().ok_or_else(|| {
        ForjarError::validation("is empty; expected a number with a unit: s, m or h")
    })?;
    let mult: u128 = match unit {
        b's' => 1,
        b'm' => 60,
        b'h' => 3600,
        _ => {
            let msg =
                format!("'{t}' has no valid unit; expected s, m or h (for example 5s, 1.5s, 2m)");
            return Err(ForjarError::validation(msg));
        }
    };
    let num = &t[..t.len() - 1];
    let (int_part, frac_part) = num.split_once('.').unwrap_or((num, ""));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(int_part) || (num.contains('.') && !digits(frac_part)) {
        return Err(ForjarError::validation(format!(
            "'{t}' is not a number with a unit; expected a non-negative decimal such as 5s or 1.5m"
        )));
    }
    let overflow = || {
        ForjarError::validation(format!(
            "'{t}' is too large; the timeout must fit in u64 seconds"
        ))
    };
    let scale = 10u128
        .checked_pow(u32::try_from(frac_part.len()).map_err(|_| overflow())?)
        .ok_or_else(overflow)?;
    let int_val: u128 = int_part.parse().map_err(|_| overflow())?;
    let frac_val: u128 = if frac_part.is_empty() {
        0
    } else {
        frac_part.parse().map_err(|_| overflow())?
    };
    let total = int_val
        .checked_mul(scale)
        .and_then(|v| v.checked_add(frac_val))
        .and_then(|v| v.checked_mul(mult))
        .ok_or_else(overflow)?;
    let secs = total.div_ceil(scale);
    if secs == 0 {
        return Err(ForjarError::validation(format!(
            "'{t}' is zero; a health check timeout must be greater than zero (a zero timeout means no limit)"
        )));
    }
    u64::try_from(secs).map_err(|_| overflow())
}
