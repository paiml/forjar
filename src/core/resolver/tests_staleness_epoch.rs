//! Direct tests for the private ISO 8601 → epoch conversion in `staleness`.
//! The existing `is_stale` tests only compare against the current clock, so
//! they never pin the epoch value for a fixed date.

use super::{is_leap, parse_iso8601_epoch};

#[test]
fn parse_iso8601_epoch_unix_origin_and_clock_fields() {
    assert_eq!(parse_iso8601_epoch("1970-01-01T00:00:00Z"), Some(0));
    // 01:02:03 is 3723 seconds into the day.
    assert_eq!(parse_iso8601_epoch("1970-01-01T01:02:03Z"), Some(3723));
}

#[test]
fn parse_iso8601_epoch_month_and_year_offsets() {
    // January is 31 days, so 1 February 1970 is 31 days after the origin.
    assert_eq!(
        parse_iso8601_epoch("1970-02-01T00:00:00Z"),
        Some(31 * 86400)
    );
    // 1970 has 365 days.
    assert_eq!(
        parse_iso8601_epoch("1971-01-01T00:00:00Z"),
        Some(365 * 86400)
    );
}

#[test]
fn parse_iso8601_epoch_counts_leap_day_2000() {
    // 2000 is divisible by 400, so it is a leap year: 29 February exists.
    assert!(is_leap(2000));
    assert_eq!(
        parse_iso8601_epoch("2000-01-01T00:00:00Z"),
        Some(946_684_800)
    );
    assert_eq!(
        parse_iso8601_epoch("2000-02-29T00:00:00Z"),
        Some(951_782_400)
    );
    assert_eq!(
        parse_iso8601_epoch("2000-03-01T00:00:00Z"),
        Some(951_868_800)
    );
}

#[test]
fn parse_iso8601_epoch_century_year_2100_is_not_leap() {
    // 2100 is divisible by 100 but not by 400, so it has no 29 February.
    assert!(!is_leap(2100));
    assert!(is_leap(2024));
    assert!(!is_leap(1900));
    assert_eq!(
        parse_iso8601_epoch("2100-03-01T00:00:00Z"),
        Some(4_107_542_400)
    );
}
