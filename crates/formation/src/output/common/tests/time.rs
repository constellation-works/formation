use time::{Date, Month};

use crate::output::common::time::short_time;

#[test]
fn utc_time_by_how_long_ago() -> Result<(), time::error::ComponentRange> {
    let today = Date::from_calendar_date(2026, Month::November, 28)?;
    assert_eq!(
        short_time(Some("2026-11-28T23:12:00Z"), today).as_deref(),
        Some("23:12")
    );
    assert_eq!(
        short_time(Some("2026-11-29T00:12:00+01:00"), today).as_deref(),
        Some("23:12")
    );
    assert_eq!(
        short_time(Some("2026-11-27T01:02:00Z"), today).as_deref(),
        Some("11-27 01:02")
    );
    assert_eq!(
        short_time(Some("2025-12-31T23:59:00Z"), today).as_deref(),
        Some("2025-12-31")
    );
    Ok(())
}

#[test]
fn no_stamp_and_a_bad_stamp_are_absent() -> Result<(), time::error::ComponentRange> {
    let today = Date::from_calendar_date(2026, Month::November, 28)?;
    assert_eq!(short_time(None, today), None);
    assert_eq!(short_time(Some("yesterday"), today), None);
    // Parses, but its UTC time is in year 10000.
    assert_eq!(short_time(Some("9999-12-31T23:59:59-01:00"), today), None);
    Ok(())
}
