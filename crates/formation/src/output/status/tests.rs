use time::{Date, Month};

use super::{short_time, take_width, wrap};

#[test]
fn utc_time_and_unknown() -> Result<(), time::error::ComponentRange> {
    let today = Date::from_calendar_date(2026, Month::November, 28)?;
    assert_eq!(short_time(Some("2026-11-28T23:12:00Z"), today), "23:12");
    assert_eq!(
        short_time(Some("2026-11-29T00:12:00+01:00"), today),
        "23:12"
    );
    assert_eq!(
        short_time(Some("2026-11-27T01:02:00Z"), today),
        "11-27 01:02"
    );
    assert_eq!(short_time(None, today), "unknown");
    Ok(())
}

#[test]
fn width_and_continuations_preserve_unicode() {
    assert_eq!(take_width("a界bc", 3), "a界");
    assert_eq!(wrap("a界bc\nlast", 3), ["a界", "bc", "las", "t"]);
}
