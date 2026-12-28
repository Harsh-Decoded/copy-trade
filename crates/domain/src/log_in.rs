//! When an XTS log in is opened, checked or left alone (brief of part 4; the rule numbers in this module are its
//! numbers). A key allows one log in at a time, so the app never takes a key back from another program by itself.

use jiff::civil::{Time, time};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::ist::{ist, ist_day};
use crate::trading_days::TradingDays;

/// From when the app logs in and loads the contract list on a trading day, in IST (rules 5 and 21).
pub const DAY_STARTS: Time = time(8, 30, 0, 0);
/// Until when the sessions are checked, in IST: a little after the close.
pub const CHECKS_END: Time = time(15, 45, 0, 0);
/// The next try when the server did not answer (rule 5).
const TRY_AGAIN_AFTER: SignedDuration = SignedDuration::from_secs(30);
/// Between two reads of the funds, which are also the check of the session (rule 17).
const CHECK_EVERY: SignedDuration = SignedDuration::from_secs(60);

/// Why the app does not log in by itself until a person presses a button. Kept over a restart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StaysOut {
    /// A person logged it out (rule 8).
    LoggedOut,
    /// Another program logged in with the key (rule 6).
    KeyTaken,
    /// The broker refused the key (rule 7).
    KeyRefused,
    /// The price connection ended too often (rule 19).
    Unsteady,
}

impl StaysOut {
    pub const ALL: [StaysOut; 4] = [StaysOut::LoggedOut, StaysOut::KeyTaken, StaysOut::KeyRefused, StaysOut::Unsteady];

    pub const fn as_str(self) -> &'static str {
        match self {
            StaysOut::LoggedOut => "logged_out",
            StaysOut::KeyTaken => "key_taken",
            StaysOut::KeyRefused => "key_refused",
            StaysOut::Unsteady => "unsteady",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|why| why.as_str() == text)
    }
}

/// What is known about one log in when the next step is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Known {
    pub stays_out: Option<StaysOut>,
    /// When the open session was opened.
    pub session_since: Option<Timestamp>,
    pub last_try: Option<Timestamp>,
    pub last_check: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Wait,
    LogIn,
    /// Read the funds, which also shows whether the session still lives.
    Check,
    /// A session of an earlier day: the broker ended it overnight, which is no reason for an alarm.
    Forget,
}

/// The next step for a log in at `now` (rules 5 to 8 and 17).
pub fn next_step(known: &Known, now: Timestamp, days: &TradingDays) -> Step {
    let past = |last: Option<Timestamp>, wait: SignedDuration| last.is_none_or(|last| is_past(last, wait, now));
    if let Some(since) = known.session_since {
        return if ist_day(since) != ist_day(now) {
            Step::Forget
        } else if known.last_check.is_none() || (is_checked_at(now, days) && past(known.last_check, CHECK_EVERY)) {
            Step::Check
        } else {
            Step::Wait
        };
    }
    if known.stays_out.is_none() && is_started(now, days) && past(known.last_try, TRY_AGAIN_AFTER) {
        Step::LogIn
    } else {
        Step::Wait
    }
}

/// Whether `wait` has passed since `last`. A clock set back counts as passed, so nothing stands still for hours.
fn is_past(last: Timestamp, wait: SignedDuration, now: Timestamp) -> bool {
    now < last || now.duration_since(last) >= wait
}

/// Whether the day's work has started: a trading day, from 08:30 IST.
pub fn is_started(now: Timestamp, days: &TradingDays) -> bool {
    let local = now.to_zoned_datetime(ist());
    days.is_trading_day(local.date()) && local.time() >= DAY_STARTS
}

/// Whether sessions and prices are watched at `now`.
pub fn is_checked_at(now: Timestamp, days: &TradingDays) -> bool {
    is_started(now, days) && now.to_zoned_datetime(ist()).time() < CHECKS_END
}

/// Why the session ended when the broker says it is no longer valid: a session of today was taken by another program
/// (rule 6), an older one simply ran out.
pub fn why_ended(since: Timestamp, now: Timestamp) -> Option<StaysOut> {
    (ist_day(since) == ist_day(now)).then_some(StaysOut::KeyTaken)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn at(text: &str) -> Timestamp {
        let local: jiff::civil::DateTime = text.parse().unwrap();
        local.to_zoned_datetime(ist()).unwrap().timestamp()
    }

    fn days() -> TradingDays {
        let year = crate::trading_days::Year { year: 2026, holidays: vec![(date(2026, 12, 25), "Christmas".into())] };
        TradingDays::new([year]).unwrap()
    }

    fn step(known: Known, now: &str) -> Step {
        next_step(&known, at(now), &days())
    }

    #[test]
    fn rule_5_the_app_logs_in_by_itself_from_0830_on_trading_days() {
        let out = Known::default();
        assert_eq!(step(out, "2026-12-28T08:29:59"), Step::Wait);
        assert_eq!(step(out, "2026-12-28T08:30:00"), Step::LogIn);
        assert_eq!(step(out, "2026-12-25T10:00:00"), Step::Wait, "a holiday");
        assert_eq!(step(out, "2026-12-26T10:00:00"), Step::Wait, "a Saturday");
    }

    #[test]
    fn rule_5_a_server_that_was_away_is_tried_again_after_30_seconds() {
        let tried = Known { last_try: Some(at("2026-12-28T10:00:00")), ..Known::default() };
        assert_eq!(step(tried, "2026-12-28T10:00:29"), Step::Wait);
        assert_eq!(step(tried, "2026-12-28T10:00:30"), Step::LogIn);
        assert_eq!(step(tried, "2026-12-28T09:00:00"), Step::LogIn, "the PC's clock was set back");
    }

    #[test]
    fn rules_6_7_8_and_19_the_app_stays_out_until_a_person_acts() {
        for why in StaysOut::ALL {
            let out = Known { stays_out: Some(why), ..Known::default() };
            assert_eq!(step(out, "2026-12-28T10:00:00"), Step::Wait, "{why:?}");
            assert_eq!(StaysOut::parse(why.as_str()), Some(why));
        }
    }

    #[test]
    fn rule_17_the_funds_are_read_at_once_and_then_every_minute_until_1545() {
        let mut open = Known { session_since: Some(at("2026-12-28T09:00:00")), ..Known::default() };
        assert_eq!(step(open, "2026-12-28T09:00:00"), Step::Check);
        assert_eq!(step(open, "2026-12-28T20:00:00"), Step::Check, "a log in by hand in the evening shows its funds");
        open.last_check = Some(at("2026-12-28T15:43:30"));
        assert_eq!(step(open, "2026-12-28T15:44:29"), Step::Wait);
        assert_eq!(step(open, "2026-12-28T15:44:30"), Step::Check);
        assert_eq!(step(open, "2026-12-28T15:45:00"), Step::Wait);
    }

    #[test]
    fn a_session_of_an_earlier_day_ran_out_and_is_no_alarm() {
        let since = at("2026-12-24T09:00:00");
        let open = Known { session_since: Some(since), last_check: Some(since), ..Known::default() };
        assert_eq!(step(open, "2026-12-28T08:00:00"), Step::Forget);
        assert_eq!(why_ended(since, at("2026-12-28T08:00:00")), None);
        assert_eq!(why_ended(since, at("2026-12-24T11:00:00")), Some(StaysOut::KeyTaken), "rule 6");
    }
}
