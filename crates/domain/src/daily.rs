//! What the app does by itself each day: the end-of-day report, the backup, and deleting its own old files (brief of
//! part 9). Which day a job is for depends only on the time that is passed in.

use std::ops::RangeInclusive;

use jiff::civil::{Date, Time};
use jiff::{Timestamp, ToSpan};

use crate::ist::ist;

/// Rule 19: the report comes after NSE and BSE have closed (15:45 for options) and before midnight.
pub const REPORT_FROM: Time = Time::constant(15, 45, 0, 0);
pub const REPORT_UNTIL: Time = Time::constant(23, 30, 0, 0);
/// Rule 24: how long the app keeps the files it made itself.
pub const KEEP_FILES_DAYS: RangeInclusive<i32> = 30..=3650;
/// Rule 30.
pub const BACKUPS_KEPT: usize = 30;
/// Rule 31: how many days without a good backup are told.
pub const DAYS_WITHOUT_BACKUP: i32 = 2;

/// The time of the report as a person types it, such as "16:00".
pub fn report_time(typed: &str) -> Result<Time, &'static str> {
    let typed = typed.trim();
    let is_written_right = matches!(typed.len(), 4 | 5) && typed.contains(':');
    let time = is_written_right.then(|| Time::strptime("%H:%M", typed).ok()).flatten();
    let time = time.ok_or("Type a time such as 16:00.")?;
    if time < REPORT_FROM || time > REPORT_UNTIL {
        return Err("The time must be from 15:45 to 23:30.");
    }
    Ok(time)
}

/// The newest day whose job at `at` should have been done by `now`: today once the time has come, before that yesterday.
pub fn last_due_day(now: Timestamp, at: Time) -> Date {
    let now = now.to_zoned_datetime(ist());
    if now.time() >= at { now.date() } else { now.date().yesterday().unwrap_or(Date::MIN) }
}

/// The moment of `at` on `day` in India.
pub fn moment(day: Date, at: Time) -> Timestamp {
    day.to_datetime(at)
        .to_zoned_datetime(ist())
        .expect("every IST time exists, because IST has no daylight saving")
        .timestamp()
}

/// The first day whose files stay when files are kept for `days` days.
pub fn first_day_kept(today: Date, days: i32) -> Date {
    today.checked_sub(days.days()).unwrap_or(Date::MIN)
}

#[cfg(test)]
mod tests {
    use jiff::civil::{date, time};

    use super::*;

    fn at(ist_time: &str) -> Timestamp {
        format!("{ist_time}+05:30").parse().unwrap()
    }

    #[test]
    fn rule_19_the_report_time_is_from_1545_to_2330() {
        assert_eq!(report_time("16:00"), Ok(time(16, 0, 0, 0)));
        assert_eq!(report_time(" 15:45 "), Ok(REPORT_FROM));
        assert_eq!(report_time("23:30"), Ok(REPORT_UNTIL));
        assert_eq!(report_time("15:44"), Err("The time must be from 15:45 to 23:30."));
        assert_eq!(report_time("23:31"), Err("The time must be from 15:45 to 23:30."));
        for typed in ["", "16", "4 pm", "16:60", "16:00:30", "1600"] {
            assert_eq!(report_time(typed), Err("Type a time such as 16:00."), "{typed}");
        }
    }

    #[test]
    fn a_job_is_due_from_its_minute_on_and_stays_due_until_the_next_one() {
        let four = time(16, 0, 0, 0);
        assert_eq!(last_due_day(at("2026-12-28T15:59:59"), four), date(2026, 12, 27));
        assert_eq!(last_due_day(at("2026-12-28T16:00:00"), four), date(2026, 12, 28));
        assert_eq!(last_due_day(at("2026-12-29T09:00:00"), four), date(2026, 12, 28));
        // Midnight in India is 18:30 UTC the day before.
        assert_eq!(last_due_day(at("2027-01-01T00:10:00"), four), date(2026, 12, 31));
    }

    #[test]
    fn a_moment_is_an_indian_time() {
        assert_eq!(moment(date(2026, 12, 28), time(16, 0, 0, 0)).to_string(), "2026-12-28T10:30:00Z");
    }

    #[test]
    fn rule_24_files_of_the_last_days_stay() {
        assert_eq!(first_day_kept(date(2026, 12, 28), 30), date(2026, 11, 28));
        assert_eq!(first_day_kept(date(2026, 12, 28), 365), date(2025, 12, 28));
    }
}
