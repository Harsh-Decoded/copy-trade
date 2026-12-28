//! The made-up contracts of the pretend XTS: a small list in the shape of the real one, with expiries that fit the day.

use jiff::civil::{Date, Weekday};
use jiff::{Timestamp, ToSpan};

/// XTS's numbers and names of the segments.
pub const NSE_CASH: u16 = 1;
pub const NSE_FO: u16 = 2;
pub const BSE_CASH: u16 = 11;
pub const BSE_FO: u16 = 12;

/// Midnight IST on 1 January 1980 and 1970 as Unix seconds: NSE times count from the first, BSE times from the second.
const NSE_TIMES_START: i64 = 315_513_000;
const BSE_TIMES_START: i64 = -19_800;

/// A time as XTS writes it in the prices of `segment`.
pub fn xts_seconds(segment: u16, at: Timestamp) -> i64 {
    at.as_second() - if matches!(segment, BSE_CASH | BSE_FO) { BSE_TIMES_START } else { NSE_TIMES_START }
}

pub(crate) fn segment_name(segment: u16) -> &'static str {
    match segment {
        NSE_CASH => "NSECM",
        NSE_FO => "NSEFO",
        BSE_CASH => "BSECM",
        BSE_FO => "BSEFO",
        _ => "OTHER",
    }
}

/// One contract: its line in the list and a price to start from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub segment: u16,
    pub number: u64,
    pub line: String,
    pub price_paise: i64,
}

impl Listed {
    /// The units of one lot, from the line.
    pub(crate) fn lot(&self) -> i64 {
        self.line.split('|').nth(12).and_then(|lot| lot.parse().ok()).unwrap_or(1)
    }
}

/// An underlying with futures and options.
struct Underlying {
    segment: u16,
    symbol: &'static str,
    /// Its contracts are numbered from here.
    numbers_from: u64,
    spot: i64,
    lot: i64,
    freeze: i64,
    strike_step: i64,
    expiry_day: Weekday,
}

const UNDERLYINGS: [Underlying; 3] = [
    Underlying {
        segment: NSE_FO,
        symbol: "NIFTY",
        numbers_from: 40_000,
        spot: 26_000,
        lot: 65,
        freeze: 1_801,
        strike_step: 50,
        expiry_day: Weekday::Tuesday,
    },
    Underlying {
        segment: NSE_FO,
        symbol: "BANKNIFTY",
        numbers_from: 50_000,
        spot: 59_000,
        lot: 30,
        freeze: 601,
        strike_step: 100,
        expiry_day: Weekday::Tuesday,
    },
    Underlying {
        segment: BSE_FO,
        symbol: "SENSEX",
        numbers_from: 1_140_000,
        spot: 85_000,
        lot: 20,
        freeze: 1_001,
        strike_step: 100,
        expiry_day: Weekday::Thursday,
    },
];

/// Strikes on each side of the spot.
const STRIKES: i64 = 20;

/// Symbol, NSE number, BSE number, price in rupees.
const SHARES: [(&str, u64, u64, i64); 4] = [
    ("RELIANCE", 2885, 500_325, 1_480),
    ("INFY", 1594, 500_209, 1_620),
    ("HDFCBANK", 1333, 500_180, 990),
    ("SBIN", 3045, 500_112, 870),
];

/// The contracts of `day`: for each underlying the futures of the month and all strikes of the next weekly and the
/// month's last expiry, and four shares on both exchanges.
pub fn contracts_of(day: Date) -> Vec<Listed> {
    let mut listed = Vec::new();
    for underlying in &UNDERLYINGS {
        let weekly = next(day, underlying.expiry_day);
        let monthly = last_of_month(weekly, underlying.expiry_day);
        listed.push(future(underlying, monthly));
        let expiries = if weekly == monthly { vec![monthly] } else { vec![weekly, monthly] };
        let mut number = underlying.numbers_from;
        for expiry in expiries {
            for step in -STRIKES..=STRIKES {
                for (option_type, code) in [(3, "CE"), (4, "PE")] {
                    number += 1;
                    let strike = underlying.spot + step * underlying.strike_step;
                    let is_monthly = expiry == monthly;
                    listed.push(option(underlying, number, expiry, is_monthly, strike, option_type, code));
                }
            }
        }
    }
    for (symbol, nse, bse, rupees) in SHARES {
        listed.push(share(NSE_CASH, symbol, nse, "EQ", rupees));
        listed.push(share(BSE_CASH, symbol, bse, "A", rupees));
    }
    listed
}

/// `weekday` on or after `day`.
pub fn next(day: Date, weekday: Weekday) -> Date {
    if day.weekday() == weekday { day } else { day.nth_weekday(1, weekday).unwrap_or(day) }
}

fn last_of_month(day: Date, weekday: Weekday) -> Date {
    day.nth_weekday_of_month(-1, weekday).unwrap_or(day)
}

fn future(underlying: &Underlying, expiry: Date) -> Listed {
    let Underlying { segment, symbol, lot, freeze, spot, .. } = underlying;
    let number = underlying.numbers_from;
    let name = format!("{symbol}{}FUT", month_name(expiry));
    let shown = expiry.strftime("%d%b%Y").to_string().to_uppercase();
    let line = format!(
        "{}|{number}|1|{symbol}|{name}|FUTIDX|{symbol}-FUTIDX|2602700{number}|{}|{}|{freeze}|0.1|{lot}|1|-1|{symbol}|\
         {expiry}T14:30:00|{symbol} {shown}|1|1|{name}",
        segment_name(*segment),
        spot * 11 / 10,
        spot * 9 / 10,
    );
    Listed { segment: *segment, number, line, price_paise: spot * 100 + 5_000 }
}

fn option(
    underlying: &Underlying,
    number: u64,
    expiry: Date,
    is_monthly: bool,
    strike: i64,
    option_type: u8,
    code: &str,
) -> Listed {
    let Underlying { segment, symbol, lot, freeze, spot, .. } = underlying;
    let middle = if is_monthly { month_name(expiry) } else { week_name(expiry) };
    let name = format!("{symbol}{middle}{strike}{code}");
    let shown = expiry.strftime("%d%b%Y").to_string().to_uppercase();
    let line = format!(
        "{}|{number}|2|{symbol}|{name}|OPTIDX|{symbol}-OPTIDX|2636501{number}|5000|0.05|{freeze}|0.05|{lot}|1|-1|{symbol}|\
         {expiry}T14:30:00|{strike}|{option_type}|{symbol} {shown} {code} {strike}|1|1|{name}",
        segment_name(*segment),
    );
    let inside = if option_type == 3 { spot - strike } else { strike - spot };
    let price_paise = inside.max(0) * 100 + 9_000 - (inside.abs() * 4).min(8_500) / 5 * 5;
    Listed { segment: *segment, number, line, price_paise }
}

fn share(segment: u16, symbol: &str, number: u64, series: &str, rupees: i64) -> Listed {
    let line = format!(
        "{}|{number}|8|{symbol}|{symbol}-{series}|{series}|{symbol}-{series}|110010000{number}|{}|{}|67662|0.05|1|1|\
         {symbol}|INE000A01000|1|1|{symbol} LTD-{series}|0|-1|-1",
        segment_name(segment),
        rupees * 11 / 10,
        rupees * 9 / 10,
    );
    Listed { segment, number, line, price_paise: rupees * 100 }
}

/// Such as "26DEC".
fn month_name(expiry: Date) -> String {
    expiry.strftime("%y%b").to_string().to_uppercase()
}

/// Such as "26D24": one sign for the month, 1 to 9, O, N or D.
fn week_name(expiry: Date) -> String {
    let month = match expiry.month() {
        10 => "O".to_owned(),
        11 => "N".to_owned(),
        12 => "D".to_owned(),
        month => month.to_string(),
    };
    format!("{}{month}{:02}", expiry.strftime("%y"), expiry.day())
}

/// The day before, for a list of yesterday.
pub fn day_before(day: Date) -> Date {
    day.checked_sub(1.day()).unwrap_or(day)
}
