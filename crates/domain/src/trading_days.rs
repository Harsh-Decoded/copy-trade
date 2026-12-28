//! On which days the exchanges trade. The holidays come from one file for each year, made from the exchanges' circulars.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use jiff::civil::{Date, Time, Weekday, time};

use crate::ist::ist;

const MARKET_OPENS: Time = time(9, 15, 0, 0);
/// Futures and options trade 15 minutes longer than the cash market; contracts that expire that day stop at 15:30.
const MARKET_CLOSES: Time = time(15, 45, 0, 0);

/// One year's weekday holidays. Weekends are closed anyway and are not listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Year {
    pub year: i16,
    pub holidays: Vec<(Date, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BadYear {
    #[error("{date} is not in {year}")]
    AnotherYear { year: i16, date: Date },
    #[error("{0} is a Saturday or Sunday")]
    Weekend(Date),
    #[error("{0} is listed twice")]
    Twice(Date),
    #[error("{0} has no name")]
    NoName(Date),
    #[error("there are two files for {0}")]
    TwoFiles(i16),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TradingDays {
    years: BTreeSet<i16>,
    holidays: BTreeMap<Date, String>,
}

impl TradingDays {
    pub fn new(years: impl IntoIterator<Item = Year>) -> Result<Self, BadYear> {
        let mut days = Self::default();
        for Year { year, holidays } in years {
            if !days.years.insert(year) {
                return Err(BadYear::TwoFiles(year));
            }
            for (date, name) in holidays {
                if date.year() != year {
                    return Err(BadYear::AnotherYear { year, date });
                }
                if is_weekend(date) {
                    return Err(BadYear::Weekend(date));
                }
                if name.trim().is_empty() {
                    return Err(BadYear::NoName(date));
                }
                if days.holidays.insert(date, name).is_some() {
                    return Err(BadYear::Twice(date));
                }
            }
        }
        Ok(days)
    }

    /// Whether a file for the year of `day` exists. Without one its holidays are not known.
    pub fn covers(&self, day: Date) -> bool {
        self.years.contains(&day.year())
    }

    /// The name of the holiday on `day`.
    pub fn holiday(&self, day: Date) -> Option<&str> {
        self.holidays.get(&day).map(String::as_str)
    }

    /// A weekday that is no known holiday. In a year without a file every weekday counts, so a missing trade file is
    /// reported rather than overlooked.
    pub fn is_trading_day(&self, day: Date) -> bool {
        !is_weekend(day) && !self.holidays.contains_key(&day)
    }

    /// Whether the exchanges trade at `now`: 09:15 to 15:45 IST on a trading day.
    pub fn is_market_open(&self, now: Timestamp) -> bool {
        let local = now.to_zoned_datetime(ist());
        self.is_trading_day(local.date()) && (MARKET_OPENS..MARKET_CLOSES).contains(&local.time())
    }

    /// `day` itself when the exchanges trade on it, else the last trading day before it.
    pub fn session_of(&self, day: Date) -> Date {
        let mut session = day;
        while !self.is_trading_day(session) {
            let Ok(before) = session.yesterday() else { break };
            session = before;
        }
        session
    }
}

fn is_weekend(day: Date) -> bool {
    matches!(day.weekday(), Weekday::Saturday | Weekday::Sunday)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn year(year: i16, holidays: &[(Date, &str)]) -> Year {
        Year { year, holidays: holidays.iter().map(|(day, name)| (*day, (*name).to_owned())).collect() }
    }

    #[test]
    fn weekends_and_holidays_are_no_trading_days() {
        let days = TradingDays::new([year(2026, &[(date(2026, 12, 25), "Christmas")])]).unwrap();
        assert!(days.is_trading_day(date(2026, 12, 24)));
        assert!(!days.is_trading_day(date(2026, 12, 25)), "a Friday, and Christmas");
        assert!(!days.is_trading_day(date(2026, 12, 26)));
        assert_eq!(days.holiday(date(2026, 12, 25)), Some("Christmas"));
        assert_eq!(days.session_of(date(2026, 12, 27)), date(2026, 12, 24), "Sunday looks back over Christmas");
        assert_eq!(days.session_of(date(2026, 12, 28)), date(2026, 12, 28));
        assert!(days.covers(date(2026, 1, 1)) && !days.covers(date(2027, 1, 1)));
        assert!(days.is_trading_day(date(2027, 1, 26)), "a year without a file: every weekday counts");
    }

    #[test]
    fn the_market_is_open_from_0915_to_1545_on_trading_days() {
        let days = TradingDays::new([year(2026, &[(date(2026, 12, 25), "Christmas")])]).unwrap();
        let is_open = |text: &str| {
            let local: jiff::civil::DateTime = text.parse().unwrap();
            days.is_market_open(local.to_zoned_datetime(ist()).unwrap().timestamp())
        };
        assert!(!is_open("2026-12-28T09:14:59") && is_open("2026-12-28T09:15:00"));
        assert!(is_open("2026-12-28T15:44:59") && !is_open("2026-12-28T15:45:00"));
        assert!(!is_open("2026-12-25T11:00:00"));
    }

    #[test]
    fn a_wrong_year_file_is_refused() {
        let christmas = date(2026, 12, 25);
        let refused = |years: Vec<Year>| TradingDays::new(years).unwrap_err();
        assert_eq!(
            refused(vec![year(2027, &[(christmas, "x")])]),
            BadYear::AnotherYear { year: 2027, date: christmas }
        );
        let saturday = date(2026, 12, 26);
        assert_eq!(refused(vec![year(2026, &[(saturday, "x")])]), BadYear::Weekend(saturday));
        assert_eq!(refused(vec![year(2026, &[(christmas, "x"), (christmas, "y")])]), BadYear::Twice(christmas));
        assert_eq!(refused(vec![year(2026, &[(christmas, " ")])]), BadYear::NoName(christmas));
        assert_eq!(refused(vec![year(2026, &[]), year(2026, &[])]), BadYear::TwoFiles(2026));
    }
}
