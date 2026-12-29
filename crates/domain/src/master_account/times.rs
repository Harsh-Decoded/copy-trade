//! When the broker is asked, and when its silence is reported (rules 6 and 15).

use jiff::civil::{Date, Time, time};
use jiff::{SignedDuration, Timestamp};

use crate::ist::{ist, ist_day};
use crate::log_in::DAY_STARTS;
use crate::trading_days::TradingDays;

/// After the last session of the exchanges, in which shares trade at the closing price.
const DAY_ENDS: Time = time(16, 0, 0, 0);
/// XTS allows one request of a kind in a second.
const BUSY: SignedDuration = SignedDuration::from_secs(1);
const QUIET: SignedDuration = SignedDuration::from_secs(60);
/// An answer that takes longer is reported in red (rule 15).
pub const NO_ANSWER_AFTER: SignedDuration = SignedDuration::from_secs(5);

/// Whether the master may trade at `now`: 08:30 to 16:00 IST on a trading day.
pub fn is_busy(now: Timestamp, days: &TradingDays) -> bool {
    let local = now.to_zoned_datetime(ist());
    days.is_trading_day(local.date()) && (DAY_STARTS..DAY_ENDS).contains(&local.time())
}

/// Whether the list is wanted every second: while the master may trade, and after that until one answer held the whole
/// day. `read_to_end` is the last day that was read so, `answered_at` the last answer. At night brokers work on their
/// servers, and then silence is no reason for an alarm.
pub fn is_wanted(now: Timestamp, answered_at: Option<Timestamp>, read_to_end: Date, days: &TradingDays) -> bool {
    let is_over = |at: Timestamp| is_read_to_the_end(at, days) == Some(ist_day(now));
    let holds_the_day = read_to_end >= ist_day(now) || answered_at.is_some_and(is_over);
    is_busy(now, days) || (is_over(now) && !holds_the_day)
}

/// When to ask next. `asked_at` is the last request.
pub fn next_read(asked_at: Option<Timestamp>, is_wanted: bool, now: Timestamp) -> Timestamp {
    let wait = if is_wanted { BUSY } else { QUIET };
    // A clock that was set back makes nothing wait for hours.
    asked_at.filter(|asked| *asked <= now).map_or(now, |asked| asked.saturating_add(wait).unwrap_or(now))
}

/// `unanswered_since` is the first request after the last answer.
pub fn is_silent(unanswered_since: Option<Timestamp>, now: Timestamp) -> bool {
    unanswered_since.is_some_and(|since| now.duration_since(since) >= NO_ANSWER_AFTER)
}

/// The trading day whose whole list an answer at `at` holds: its trades are over, and none can be missing (rule 14).
pub fn is_read_to_the_end(at: Timestamp, days: &TradingDays) -> Option<Date> {
    let local = at.to_zoned_datetime(ist());
    (days.is_trading_day(local.date()) && local.time() >= DAY_ENDS).then(|| local.date())
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn at(day: i8, hour: i8, minute: i8, second: i8) -> Timestamp {
        date(2026, 12, day).at(hour, minute, second, 0).to_zoned_datetime(ist()).unwrap().timestamp()
    }

    #[test]
    fn rule_6_the_list_is_read_every_second_of_the_trading_day_and_every_minute_otherwise() {
        let days = TradingDays::default();
        let read = date(2026, 12, 24);
        let next = |asked: Timestamp| {
            let wanted = is_wanted(asked, Some(asked), read, &days);
            next_read(Some(asked), wanted, asked).duration_since(asked).as_secs()
        };
        assert_eq!(next(at(28, 8, 29, 59)), 60);
        assert_eq!(next(at(28, 8, 30, 0)), 1);
        assert_eq!(next(at(28, 15, 59, 59)), 1);
        assert_eq!(next(at(28, 16, 0, 0)), 60);
        assert_eq!(next(at(27, 11, 0, 0)), 60, "a Sunday");
        let now = at(28, 8, 30, 0);
        assert_eq!(next_read(None, true, now), now, "the first one at once");
        assert_eq!(next_read(Some(at(28, 8, 29, 30)), true, now), at(28, 8, 29, 31), "the day starts on time");
        assert_eq!(next_read(Some(at(28, 9, 0, 0)), true, now), now, "the PC's clock was set back");
    }

    #[test]
    fn rule_15_without_an_answer_for_five_seconds_it_is_red() {
        let asked = at(28, 11, 0, 0);
        assert!(!is_silent(Some(asked), at(28, 11, 0, 4)));
        assert!(is_silent(Some(asked), at(28, 11, 0, 5)));
        assert!(!is_silent(None, at(28, 11, 0, 5)));
    }

    #[test]
    fn rule_15_after_four_the_list_is_wanted_until_one_answer_held_the_whole_day() {
        let days = TradingDays::default();
        let (before, evening) = (at(28, 15, 59, 58), at(28, 18, 0, 0));
        let wanted = |answered, read_to_end| is_wanted(evening, answered, read_to_end, &days);
        assert!(wanted(Some(before), date(2026, 12, 24)));
        assert!(wanted(None, date(2026, 12, 24)), "the app was started in the evening");
        assert!(!wanted(Some(at(28, 16, 0, 0)), date(2026, 12, 24)));
        assert!(!wanted(None, date(2026, 12, 28)), "a restart after that");
        assert!(!is_wanted(at(27, 18, 0, 0), None, date(2026, 12, 24), &days), "a Sunday");
    }

    #[test]
    fn rule_14_a_day_is_read_to_its_end_by_an_answer_after_four_on_that_day() {
        let days = TradingDays::default();
        assert_eq!(is_read_to_the_end(at(28, 15, 59, 59), &days), None);
        assert_eq!(is_read_to_the_end(at(28, 16, 0, 0), &days), Some(date(2026, 12, 28)));
        assert_eq!(is_read_to_the_end(at(27, 18, 0, 0), &days), None, "a Sunday");
    }
}
