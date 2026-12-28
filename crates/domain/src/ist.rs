//! Indian time. Times are stored in UTC and turned into IST only to show them or to find a day's start.

use std::sync::LazyLock;

use jiff::Timestamp;
use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;

/// Asia/Kolkata. The time zone data is built into the app, so this never depends on the computer's own copy.
pub fn ist() -> TimeZone {
    static ZONE: LazyLock<TimeZone> =
        LazyLock::new(|| TimeZone::get("Asia/Kolkata").expect("the bundled time zone data holds Asia/Kolkata"));
    ZONE.clone()
}

/// The IST day that `at` falls in.
pub fn ist_day(at: Timestamp) -> Date {
    at.to_zoned_datetime(ist()).date()
}

/// The first moment of `day` in IST.
pub fn start_of_day(day: Date) -> Timestamp {
    day.to_datetime(Time::midnight())
        .to_zoned_datetime(ist())
        .expect("every IST time exists, because IST has no daylight saving")
        .timestamp()
}

/// The first moment of `day` and of the day after it: a day's records are those from the first up to the second.
pub fn day_bounds(day: Date) -> (Timestamp, Timestamp) {
    (start_of_day(day), start_of_day(day.tomorrow().unwrap_or(Date::MAX)))
}

/// Such as "10:52".
pub fn hour_and_minute(at: Timestamp) -> String {
    at.to_zoned_datetime(ist()).strftime("%H:%M").to_string()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn an_ist_day_starts_at_1830_utc_the_evening_before() {
        let (from, to) = day_bounds(date(2026, 12, 28));
        assert_eq!(from.to_string(), "2026-12-27T18:30:00Z");
        assert_eq!(to.to_string(), "2026-12-28T18:30:00Z");
        assert_eq!(ist_day(from), date(2026, 12, 28));
        assert_eq!(ist_day("2026-12-27T18:29:59Z".parse().unwrap()), date(2026, 12, 27));
    }

    #[test]
    fn hours_and_minutes_are_indian() {
        assert_eq!(hour_and_minute("2026-12-28T05:22:02Z".parse().unwrap()), "10:52");
    }
}
