//! Calendar days. The engine's date is the calendar day in New York, which is
//! the exchanges' time zone, and a bar's day is its timestamp read in the
//! exchange's time zone.

use time::macros::format_description;
use time::{Date, OffsetDateTime};
use time_tz::{Offset, TimeZone, timezones};

pub const NEW_YORK: &str = "America/New_York";

/// The calendar day of a moment in a named time zone. `None` when the zone is
/// not known.
pub fn date_in_zone(moment: OffsetDateTime, zone: &str) -> Option<Date> {
    let tz = timezones::get_by_name(zone)?;
    let offset = tz.get_offset_utc(&moment).to_utc();
    Some(moment.to_offset(offset).date())
}

/// The calendar day in New York at a moment.
pub fn new_york_date(moment: OffsetDateTime) -> Date {
    date_in_zone(moment, NEW_YORK).unwrap_or_else(|| moment.date())
}

/// The calendar day in New York now. The live app gives this to the engine.
pub fn today_in_new_york() -> Date {
    new_york_date(OffsetDateTime::now_utc())
}

/// A moment on the clock of a named time zone, or as it was when the zone is
/// not known.
pub fn in_zone(moment: OffsetDateTime, zone: &str) -> OffsetDateTime {
    timezones::get_by_name(zone).map_or(moment, |tz| {
        moment.to_offset(tz.get_offset_utc(&moment).to_utc())
    })
}

/// A moment on New York's clock.
pub fn in_new_york(moment: OffsetDateTime) -> OffsetDateTime {
    in_zone(moment, NEW_YORK)
}

/// A moment as text: the day and the time in New York.
pub fn new_york_text(moment: OffsetDateTime) -> String {
    let local = in_new_york(moment);
    format!(
        "{} {:02}:{:02} New York time",
        local.date(),
        local.hour(),
        local.minute()
    )
}

/// A date in short, such as `24 Dec`.
pub fn short_text(date: Date) -> String {
    date.format(format_description!("[day padding:none] [month repr:short]"))
        .unwrap_or_else(|_| date.to_string())
}

/// A moment on New York's clock, such as `25 Dec at 19:26 New York time`.
pub fn clock_text(moment: OffsetDateTime) -> String {
    let local = in_new_york(moment);
    format!(
        "{} at {:02}:{:02} New York time",
        short_text(local.date()),
        local.hour(),
        local.minute()
    )
}

/// The calendar day in New York of a file's modified time.
pub fn new_york_date_of(modified: std::time::SystemTime) -> Date {
    new_york_date(OffsetDateTime::from(modified))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::{date, datetime};

    #[test]
    fn an_evening_in_new_york_is_still_that_day() {
        // 02:30 UTC on the 3rd is 21:30 on the 2nd in New York, in winter.
        assert_eq!(
            new_york_date(datetime!(2026-01-03 02:30 UTC)),
            date!(2026 - 01 - 02)
        );
        // In summer New York is four hours behind.
        assert_eq!(
            new_york_date(datetime!(2026-07-03 03:30 UTC)),
            date!(2026 - 07 - 02)
        );
        assert_eq!(
            new_york_date(datetime!(2026-07-03 04:30 UTC)),
            date!(2026 - 07 - 03)
        );
    }

    #[test]
    fn a_moment_is_shown_in_new_york_time() {
        assert_eq!(
            new_york_text(datetime!(2026-12-25 23:02:40 UTC)),
            "2026-12-25 18:02 New York time"
        );
        assert_eq!(
            new_york_text(datetime!(2026-07-03 03:30 UTC)),
            "2026-07-02 23:30 New York time"
        );
    }

    #[test]
    fn a_bar_stamped_at_the_open_falls_on_its_own_day() {
        // 09:30 in New York on 2026-12-24 is 14:30 UTC.
        let open = OffsetDateTime::from_unix_timestamp(1_798_122_600).unwrap();
        assert_eq!(date_in_zone(open, NEW_YORK), Some(date!(2026 - 12 - 24)));
        assert_eq!(date_in_zone(open, "Nowhere/Unknown"), None);
    }
}
