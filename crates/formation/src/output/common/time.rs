//! The one short time every human view prints.

use time::format_description::well_known::Rfc3339;
use time::{Date, OffsetDateTime, UtcOffset};

/// Today's date in UTC, the day [`short_time`] compares a stamp with.
pub(in crate::output) fn today() -> Date {
    OffsetDateTime::now_utc().date()
}

/// An RFC 3339 stamp in UTC as `HH:MM` for `today`, `MM-DD HH:MM` for another day of its year and
/// `YYYY-MM-DD` for another year, or `None` when there is no stamp, it does not parse or its UTC
/// time is out of range.
pub(in crate::output) fn short_time(stamp: Option<&str>, today: Date) -> Option<String> {
    let time = OffsetDateTime::parse(stamp?, &Rfc3339)
        .ok()?
        .checked_to_offset(UtcOffset::UTC)?;
    let month = u8::from(time.month());
    let text = if time.date() == today {
        format!("{:02}:{:02}", time.hour(), time.minute())
    } else if time.year() == today.year() {
        format!(
            "{month:02}-{:02} {:02}:{:02}",
            time.day(),
            time.hour(),
            time.minute()
        )
    } else {
        format!("{:04}-{month:02}-{:02}", time.year(), time.day())
    };
    Some(text)
}
