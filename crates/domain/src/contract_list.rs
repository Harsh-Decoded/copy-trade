//! The daily contract list: what can be traded today, with lot sizes, price steps and freeze quantities (brief of part
//! 4; the rule numbers in this module are its numbers). The engine reads the broker's text and hands the contracts in.

use std::collections::{BTreeSet, HashMap};

use crate::master_file::{Kind, OptionType, TradedContract};
use crate::mirroring::{Contract, Segment};

/// The series whose shares a trade file means when it names none.
const USUAL_SERIES: &str = "EQ";

/// One contract of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedContract {
    pub contract: TradedContract,
    /// The exchange's number, which prices and orders name.
    pub number: u64,
    /// As the exchange writes the contract in one word, such as "SENSEX26DEC85000CE".
    pub name: String,
    pub sizes: Contract,
}

/// The contracts of one day, over all segments that are loaded.
#[derive(Debug, Clone, Default)]
pub struct ContractList {
    contracts: Vec<ListedContract>,
    by_contract: HashMap<TradedContract, usize>,
    by_name: HashMap<(Segment, String), Named>,
    by_number: HashMap<(Segment, u64), usize>,
    segments: BTreeSet<Segment>,
}

/// What one name in the list stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Named {
    One(usize),
    Several,
}

impl ContractList {
    pub fn new(contracts: impl IntoIterator<Item = ListedContract>) -> Self {
        let mut list = Self::default();
        for listed in contracts {
            let at = list.contracts.len();
            list.by_contract.insert(as_listed(&listed.contract), at);
            list.by_name
                .entry((listed.contract.segment, listed.name.to_ascii_uppercase()))
                .and_modify(|named| *named = Named::Several)
                .or_insert(Named::One(at));
            list.by_number.insert((listed.contract.segment, listed.number), at);
            list.segments.insert(listed.contract.segment);
            list.contracts.push(listed);
        }
        list
    }

    pub fn len(&self) -> usize {
        self.contracts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.contracts.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &ListedContract> {
        self.contracts.iter()
    }

    /// The listed contract of a trade; None means it is not mirrored (rule 23).
    pub fn find(&self, contract: &TradedContract) -> Option<&ListedContract> {
        self.by_contract.get(&as_listed(contract)).map(|at| &self.contracts[*at])
    }

    /// The contract with the exchange's number.
    pub fn numbered(&self, segment: Segment, number: u64) -> Option<&ListedContract> {
        self.by_number.get(&(segment, number)).map(|at| &self.contracts[*at])
    }

    /// Whether the contracts of a segment are loaded.
    pub fn has(&self, segment: Segment) -> bool {
        self.segments.contains(&segment)
    }

    /// The contract that a BSE trade file names with its month but without its day, such as "SENSEX26DEC85000CE" (rule
    /// 23): the one the list writes in the same way, else the only one of that month. Several that fit are not guessed.
    pub fn monthly(&self, segment: Segment, name: &str) -> Option<&TradedContract> {
        let name = name.to_ascii_uppercase();
        match self.by_name.get(&(segment, name.clone())) {
            Some(Named::One(at)) => return Some(&self.contracts[*at].contract),
            Some(Named::Several) => return None,
            None => {}
        }
        let wanted = MonthlyName::parse(&name)?;
        let mut fitting = self.contracts.iter().filter(|listed| wanted.fits(segment, &listed.contract));
        let one = fitting.next()?;
        fitting.next().is_none().then_some(&one.contract)
    }
}

/// Whether a name without its expiry day, such as "SENSEX26DEC85000CE", can stand for this contract.
pub fn may_be_named(contract: &TradedContract, name: &str) -> bool {
    MonthlyName::parse(&name.to_ascii_uppercase()).is_some_and(|wanted| wanted.fits(contract.segment, contract))
}

/// A share is found by its series on NSE, where a file without one means EQ. BSE's groups of shares change from day to
/// day and never tell two shares apart, so they are left out.
fn as_listed(contract: &TradedContract) -> TradedContract {
    let mut contract = contract.clone();
    if let Kind::Share { series } = &mut contract.kind {
        if contract.segment == Segment::BseCash {
            series.clear();
        } else if series.is_empty() {
            series.push_str(USUAL_SERIES);
        }
    }
    contract
}

/// A name such as "SENSEX26DEC85000CE" or "SENSEX26DECFUT" in its parts.
struct MonthlyName<'n> {
    symbol: &'n str,
    year: i16,
    month: i8,
    /// None for a future.
    option: Option<(rust_decimal::Decimal, OptionType)>,
}

impl<'n> MonthlyName<'n> {
    const MONTHS: [&'static str; 12] =
        ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

    fn parse(name: &'n str) -> Option<Self> {
        let digits = name.find(|c: char| c.is_ascii_digit())?;
        let (symbol, rest) = name.split_at(digits);
        let year = 2000 + rest.get(..2)?.parse::<i16>().ok()?;
        let month = Self::MONTHS.iter().position(|month| Some(*month) == rest.get(2..5))?;
        let month = i8::try_from(month + 1).ok()?;
        let end = rest.get(5..)?;
        let option = if end == "FUT" {
            None
        } else {
            let (strike, code) = end.split_at_checked(end.len().checked_sub(2)?)?;
            Some((strike.parse::<rust_decimal::Decimal>().ok()?.normalize(), OptionType::from_code(code)?))
        };
        (!symbol.is_empty()).then_some(Self { symbol, year, month, option })
    }

    fn fits(&self, segment: Segment, contract: &TradedContract) -> bool {
        let is_kind = match (&contract.kind, &self.option) {
            (Kind::Future { .. }, None) => true,
            (Kind::Option { strike, option_type, .. }, Some(option)) => (*strike, *option_type) == *option,
            _ => false,
        };
        is_kind
            && contract.segment == segment
            && contract.symbol == self.symbol
            && contract.expiry().is_some_and(|expiry| (expiry.year(), expiry.month()) == (self.year, self.month))
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::{Date, date};
    use rust_decimal::Decimal;

    use super::*;

    fn contract(segment: Segment, symbol: &str, kind: Kind) -> TradedContract {
        TradedContract { segment, symbol: symbol.to_owned(), kind }
    }

    fn call(expiry: Date, strike: i64) -> Kind {
        Kind::Option { expiry, strike: Decimal::from(strike), option_type: OptionType::Call }
    }

    fn share(series: &str) -> Kind {
        Kind::Share { series: series.to_owned() }
    }

    fn list(contracts: Vec<(TradedContract, &str)>) -> ContractList {
        let sizes = Contract::new(20, Decimal::new(5, 2), Some(1001)).unwrap();
        ContractList::new(contracts.into_iter().enumerate().map(|(at, (contract, name))| ListedContract {
            contract,
            number: 1000 + at as u64,
            name: name.to_owned(),
            sizes: sizes.clone(),
        }))
    }

    #[test]
    fn rule_23_a_contract_is_found_with_its_number_or_not_at_all() {
        let nifty = contract(Segment::NseFo, "NIFTY", call(date(2026, 12, 29), 26000));
        let list = list(vec![(nifty.clone(), "NIFTY26DEC26000CE")]);
        assert_eq!(list.find(&nifty).unwrap().number, 1000);
        assert!(list.find(&contract(Segment::NseFo, "NIFTY", call(date(2026, 12, 29), 26050))).is_none());
        assert!(list.find(&contract(Segment::BseFo, "NIFTY", call(date(2026, 12, 29), 26000))).is_none());
        assert_eq!((list.len(), list.is_empty()), (1, false));
        assert_eq!(list.numbered(Segment::NseFo, 1000).map(|listed| &listed.contract), Some(&nifty));
        assert!(list.numbered(Segment::BseFo, 1000).is_none() && list.numbered(Segment::NseFo, 1001).is_none());
        assert_eq!((list.has(Segment::NseFo), list.has(Segment::BseFo)), (true, false));
    }

    #[test]
    fn shares_are_found_by_series_on_nse_and_by_name_on_bse() {
        let list = list(vec![
            (contract(Segment::NseCash, "RELIANCE", share("EQ")), "RELIANCE-EQ"),
            (contract(Segment::NseCash, "RELIANCE", share("BL")), "RELIANCE-BL"),
            (contract(Segment::BseCash, "RELIANCE", share("A")), "RELIANCE-A"),
        ]);
        let number =
            |segment, series| list.find(&contract(segment, "RELIANCE", share(series))).map(|listed| listed.number);
        assert_eq!((number(Segment::NseCash, ""), number(Segment::NseCash, "BL")), (Some(1000), Some(1001)));
        assert_eq!(number(Segment::NseCash, "BE"), None);
        assert_eq!((number(Segment::BseCash, ""), number(Segment::BseCash, "X")), (Some(1002), Some(1002)));
    }

    #[test]
    fn rule_23_a_monthly_name_is_the_one_contract_that_fits() {
        let (weekly, monthly) = (date(2026, 12, 24), date(2026, 12, 31));
        let sensex = |kind| contract(Segment::BseFo, "SENSEX", kind);
        let list = list(vec![
            (sensex(call(weekly, 85000)), "SENSEX26D2485000CE"),
            (sensex(call(monthly, 85000)), "SENSEX26DEC85000CE"),
            (sensex(call(monthly, 86000)), "written otherwise"),
            (sensex(call(weekly, 87000)), "written otherwise too"),
            (sensex(call(monthly, 87000)), "and this one"),
            (sensex(Kind::Future { expiry: monthly }), "SENSEX DEC FUT"),
        ]);
        let expiry = |name| list.monthly(Segment::BseFo, name).and_then(TradedContract::expiry);
        assert_eq!(expiry("SENSEX26DEC85000CE"), Some(monthly), "the list writes it in the same way");
        assert_eq!(expiry("sensex26dec86000ce"), Some(monthly), "the only one of December");
        assert_eq!(expiry("SENSEX26DEC87000CE"), None, "two fit, so it is not guessed");
        assert_eq!(expiry("SENSEX26DECFUT"), Some(monthly));
        for unknown in
            ["SENSEX26NOV85000CE", "BANKEX26DEC85000CE", "SENSEX26DEC85000PE", "SENSEX26DEC", "26DECFUT", "é"]
        {
            assert_eq!(expiry(unknown), None, "{unknown}");
        }
        assert!(list.monthly(Segment::NseFo, "SENSEX26DEC85000CE").is_none());
    }
}
