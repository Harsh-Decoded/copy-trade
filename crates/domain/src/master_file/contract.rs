//! The contract a trade names. The files carry everything that is needed to tell contracts apart; lot sizes and price
//! steps come from the daily contract list (part 4).

use std::fmt;

use jiff::civil::Date;
use rust_decimal::Decimal;

use crate::mirroring::Segment;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OptionType {
    Call,
    Put,
}

impl OptionType {
    pub const fn code(self) -> &'static str {
        match self {
            OptionType::Call => "CE",
            OptionType::Put => "PE",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "CE" => Some(OptionType::Call),
            "PE" => Some(OptionType::Put),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Future {
        expiry: Date,
    },
    Option {
        expiry: Date,
        strike: Decimal,
        option_type: OptionType,
    },
    /// A share, with the series of NSE cash ("EQ"); empty when the file has none.
    Share {
        series: String,
    },
}

/// Two trades are in the same contract when these are equal.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TradedContract {
    pub segment: Segment,
    pub symbol: String,
    pub kind: Kind,
}

/// Why a contract in one word cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BadName {
    /// A monthly contract: the word holds the month, not the day.
    NoExpiryDay,
    Unknown,
}

impl TradedContract {
    pub fn expiry(&self) -> Option<Date> {
        match self.kind {
            Kind::Future { expiry } | Kind::Option { expiry, .. } => Some(expiry),
            Kind::Share { .. } => None,
        }
    }

    /// Reads BSE's word for a contract that expires in any week but the month's last, such as SENSEX26N0581000CE:
    /// symbol, two digits of the year, one sign for the month (1 to 9, O, N, D), the day, the strike, CE or PE.
    pub(super) fn from_name(segment: Segment, name: &str) -> Result<Self, BadName> {
        Self::weekly_option(segment, name).ok_or_else(|| {
            let digits = name.find(|c: char| c.is_ascii_digit());
            let month = digits.and_then(|at| name.get(at + 2..at + 5));
            if month.is_some_and(|month| month.chars().all(|c| c.is_ascii_uppercase())) {
                BadName::NoExpiryDay
            } else {
                BadName::Unknown
            }
        })
    }

    fn weekly_option(segment: Segment, name: &str) -> Option<Self> {
        let symbol = &name[..name.find(|c: char| c.is_ascii_digit())?];
        let rest = &name[symbol.len()..];
        let (year, month, day) = (rest.get(..2)?, rest.get(2..3)?, rest.get(3..5)?);
        let month: i8 = match month {
            "O" => 10,
            "N" => 11,
            "D" => 12,
            digit => digit.parse().ok()?,
        };
        let expiry = Date::new(2000 + year.parse::<i16>().ok()?, month, day.parse().ok()?).ok()?;
        let end = rest.get(5..)?;
        let option_type = OptionType::from_code(end.get(end.len().checked_sub(2)?..)?)?;
        let strike: Decimal = end[..end.len() - 2].parse().ok()?;
        if symbol.is_empty() || strike <= Decimal::ZERO {
            return None;
        }
        let kind = Kind::Option { expiry, strike: strike.normalize(), option_type };
        Some(Self { segment, symbol: symbol.to_owned(), kind })
    }
}

/// Such as "NIFTY 29 Dec 2026 26000 CE", "NIFTY 29 Dec 2026 FUT" or "RELIANCE".
impl fmt::Display for TradedContract {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let day = |expiry: Date| expiry.strftime("%-d %b %Y").to_string();
        match &self.kind {
            Kind::Future { expiry } => write!(f, "{} {} FUT", self.symbol, day(*expiry)),
            Kind::Option { expiry, strike, option_type } => {
                write!(f, "{} {} {strike} {}", self.symbol, day(*expiry), option_type.code())
            }
            Kind::Share { series } if series.is_empty() || series == "EQ" => f.write_str(&self.symbol),
            Kind::Share { series } => write!(f, "{} {series}", self.symbol),
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn contracts_are_named_as_on_the_approved_pictures() {
        let contract = |symbol: &str, kind| TradedContract { segment: Segment::NseFo, symbol: symbol.to_owned(), kind };
        let expiry = date(2026, 12, 29);
        let option = Kind::Option { expiry, strike: Decimal::from(26000), option_type: OptionType::Call };
        assert_eq!(contract("NIFTY", option).to_string(), "NIFTY 29 Dec 2026 26000 CE");
        assert_eq!(contract("NIFTY", Kind::Future { expiry }).to_string(), "NIFTY 29 Dec 2026 FUT");
        let share = |series: &str| contract("RELIANCE", Kind::Share { series: series.to_owned() }).to_string();
        assert_eq!((share("EQ"), share(""), share("BE")), ("RELIANCE".into(), "RELIANCE".into(), "RELIANCE BE".into()));
    }

    #[test]
    fn a_weekly_contract_in_one_word_is_read_and_a_monthly_one_is_not_guessed() {
        let read = |name| TradedContract::from_name(Segment::BseFo, name);
        assert_eq!(read("SENSEX26N0581000CE").unwrap().to_string(), "SENSEX 5 Nov 2026 81000 CE");
        assert_eq!(read("BANKEX2710462500.50PE").unwrap().to_string(), "BANKEX 4 Jan 2027 62500.5 PE");
        assert_eq!(read("SENSEX26NOV81000CE"), Err(BadName::NoExpiryDay));
        assert_eq!(read("SENSEX26NOVFUT"), Err(BadName::NoExpiryDay));
        for name in ["", "SENSEX", "SENSEX26N3281000CE", "26N0581000CE", "SENSEX26N05CE", "SENSEX26N0581000", "é26N05"]
        {
            assert_eq!(read(name), Err(BadName::Unknown), "{name}");
        }
    }
}
