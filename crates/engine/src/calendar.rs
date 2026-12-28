//! The holiday files of crates/engine/calendar/, built into the app. A year joins the list once Smit approves its file.

use domain::trading_days::{TradingDays, Year};
use jiff::civil::Date;
use serde::Deserialize;

const YEAR_FILES: [&str; 2] = [include_str!("../calendar/2026.toml"), include_str!("../calendar/2027.toml")];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct YearFile {
    year: i16,
    /// The circulars the list comes from; kept with it for whoever checks it.
    sources: Vec<String>,
    holidays: Vec<Holiday>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Holiday {
    date: Date,
    name: String,
}

fn read(files: &[&str]) -> Result<TradingDays, String> {
    let mut years = Vec::new();
    for file in files {
        let file: YearFile = toml::from_str(file).map_err(|e| e.to_string())?;
        if file.sources.iter().all(|source| source.trim().is_empty()) {
            return Err(format!("the file of {} names no circular", file.year));
        }
        let holidays = file.holidays.into_iter().map(|holiday| (holiday.date, holiday.name)).collect();
        years.push(Year { year: file.year, holidays });
    }
    TradingDays::new(years).map_err(|e| e.to_string())
}

/// The trading days of the years that are built in.
pub fn trading_days() -> TradingDays {
    read(&YEAR_FILES).expect("the holiday files are checked by a test before every build")
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn the_built_in_holiday_files_are_sound() {
        let days = read(&YEAR_FILES).unwrap();
        assert!(days.covers(date(2026, 1, 1)) && days.covers(date(2027, 12, 31)));
        assert_eq!(days.holiday(date(2026, 12, 25)), Some("Christmas"));
        assert_eq!(days.holiday(date(2027, 1, 26)), Some("Republic Day"));
        let closed = |year: i16| {
            let first = date(year, 1, 1);
            first
                .series(jiff::Span::new().days(1))
                .take_while(|day| day.year() == year)
                .filter(|&day| !days.is_trading_day(day))
                .count()
        };
        // 104 weekend days in each year, 16 weekday holidays in 2026 and 10 in 2027.
        assert_eq!((closed(2026), closed(2027)), (120, 114));
    }

    #[test]
    fn a_file_without_its_circulars_is_refused() {
        assert!(read(&["year = 2028\nsources = []\nholidays = []"]).is_err());
    }
}
