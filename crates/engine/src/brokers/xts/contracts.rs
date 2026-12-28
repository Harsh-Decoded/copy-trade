//! Reading XTS's instrument list: one line for each contract, its values separated by "|", in the order that the
//! documents give for futures, options and shares. A line that cannot be read is left out and counted; its contract is
//! then not in the list and is not mirrored (rule 23).

use std::str::FromStr;

use domain::contract_list::ListedContract;
use domain::master_file::{Kind, OptionType, TradedContract};
use domain::mirroring::{Contract, Segment};
use jiff::civil::Date;
use rust_decimal::Decimal;

use super::segment_from_name;

/// XTS's numbers for the kinds of instruments; spreads and indices are passed over.
const FUTURE: &str = "1";
const OPTION: &str = "2";
const SHARE: &str = "8";
const CALL: &str = "3";
const PUT: &str = "4";

/// Where the values stand that all three kinds share.
const NUMBER: usize = 1;
const KIND: usize = 2;
const SYMBOL: usize = 3;
const NAME: usize = 4;
const SERIES: usize = 5;
const FREEZE: usize = 10;
const PRICE_STEP: usize = 11;
const LOT: usize = 12;
const MULTIPLIER: usize = 13;
const EXPIRY: usize = 16;
const STRIKE: usize = 17;
const OPTION_TYPE: usize = 18;

/// The contracts of one answer.
#[derive(Debug, Default)]
pub struct ReadContracts {
    pub contracts: Vec<ListedContract>,
    /// Lines of futures, options and shares that could not be read.
    pub unread: usize,
}

pub fn read_contracts(text: &str) -> ReadContracts {
    let mut read = ReadContracts::default();
    for line in text.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        let Some(segment) = cells.first().and_then(|name| segment_from_name(name)) else { continue };
        if !matches!((segment.is_cash(), cells.get(KIND)), (false, Some(&(FUTURE | OPTION))) | (true, Some(&SHARE))) {
            continue;
        }
        match read_line(segment, &cells) {
            Some(contract) => read.contracts.push(contract),
            None => read.unread += 1,
        }
    }
    read
}

fn read_line(segment: Segment, cells: &[&str]) -> Option<ListedContract> {
    // Where the fraction stands by which the exchange scales the prices of a contract.
    let (kind, fraction) = match *cells.get(KIND)? {
        FUTURE => (Kind::Future { expiry: expiry(cells)? }, 18),
        OPTION => {
            let option_type = match *cells.get(OPTION_TYPE)? {
                CALL => OptionType::Call,
                PUT => OptionType::Put,
                _ => return None,
            };
            let strike: Decimal = value(cells, STRIKE)?;
            (Kind::Option { expiry: expiry(cells)?, strike: strike.normalize(), option_type }, 20)
        }
        _ => (Kind::Share { series: (*cells.get(SERIES)?).to_owned() }, 16),
    };
    // Prices that are scaled would have to be converted before any rule could use them.
    let is_plain = [MULTIPLIER, fraction, fraction + 1]
        .into_iter()
        .all(|at| value::<Decimal>(cells, at).is_some_and(|factor| factor == Decimal::ONE));
    let symbol = cells.get(SYMBOL).filter(|symbol| !symbol.is_empty())?;
    let freeze = value::<Decimal>(cells, FREEZE).and_then(whole).filter(|units| *units > 0);
    let sizes = Contract::new(value::<Decimal>(cells, LOT).and_then(whole)?, value(cells, PRICE_STEP)?, freeze).ok()?;
    is_plain.then_some(ListedContract {
        contract: TradedContract { segment, symbol: symbol.to_ascii_uppercase(), kind },
        number: value(cells, NUMBER)?,
        name: (*cells.get(NAME)?).to_owned(),
        sizes,
    })
}

fn value<T: FromStr>(cells: &[&str], at: usize) -> Option<T> {
    cells.get(at)?.parse().ok()
}

fn whole(number: Decimal) -> Option<i64> {
    number.is_integer().then(|| i64::try_from(number).ok()).flatten()
}

/// The day of "2026-02-17T14:30:00".
fn expiry(cells: &[&str]) -> Option<Date> {
    cells.get(EXPIRY)?.split('T').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use rust_decimal_macros::dec;

    use super::*;

    const FUTURE_LINE: &str = "NSEFO|49229|1|NIFTY|NIFTY26JANFUT|FUTIDX|NIFTY-FUTIDX|2602700049229|28369.8|23211.8|1801|0.1|65|1|-1|Nifty 50|2026-01-27T14:30:00|NIFTY 27JAN2026|1|1|NIFTY26JANFUT";
    const OPTION_LINE: &str = "BSEFO|1144001|2|SENSEX|SENSEX26DEC85000CE|IO|SENSEX-IO|2636501144001|900|0.05|1001|0.05|20|1|-1|SENSEX|2026-12-31T14:30:00|85000|3|SENSEX 31DEC2026 CE 85000|1|1|SENSEX26DEC85000CE";
    const SHARE_LINE: &str = "NSECM|2885|8|RELIANCE|RELIANCE-EQ|EQ|RELIANCE-EQ|1100100002885|1598|1307.6|67662|0.1|1|1|RELIANCE|INE002A01018|1|1|RELIANCE INDUSTRIES LTD-EQ|0|-1|-1";

    #[test]
    fn rule_21_futures_options_and_shares_are_read_with_their_sizes() {
        let read = read_contracts(&format!("{FUTURE_LINE}\n{OPTION_LINE}\n\n{SHARE_LINE}\n"));
        assert_eq!((read.contracts.len(), read.unread), (3, 0));
        let words: Vec<String> = read.contracts.iter().map(|listed| listed.contract.to_string()).collect();
        assert_eq!(words, ["NIFTY 27 Jan 2026 FUT", "SENSEX 31 Dec 2026 85000 CE", "RELIANCE"]);
        let future = &read.contracts[0];
        assert_eq!((future.number, future.name.as_str()), (49229, "NIFTY26JANFUT"));
        assert_eq!(future.sizes, Contract::new(65, dec!(0.1), Some(1801)).unwrap());
        assert_eq!(read.contracts[2].sizes.lot(), 1);
    }

    #[test]
    fn rule_23_a_line_that_cannot_be_read_is_left_out_and_counted() {
        let scaled = FUTURE_LINE.replace("|65|1|-1|", "|65|100|-1|");
        let without_lot = OPTION_LINE.replace("|0.05|20|1|", "|0.05|0|1|");
        let without_day = OPTION_LINE.replace("2026-12-31T14:30:00", "soon");
        let read = read_contracts(&[scaled.as_str(), &without_lot, &without_day, "NSEFO|1|2|NIFTY"].join("\n"));
        assert_eq!((read.contracts.len(), read.unread), (0, 4));
    }

    #[test]
    fn other_segments_spreads_and_indices_are_passed_over() {
        let spread = FUTURE_LINE.replace("|49229|1|", "|49229|4|");
        let index = SHARE_LINE.replace("|2885|8|", "|26000|16|");
        let currency = FUTURE_LINE.replace("NSEFO", "NSECD");
        let read = read_contracts(&[spread, index, currency].join("\n"));
        assert_eq!((read.contracts.len(), read.unread), (0, 0));
    }

    #[test]
    fn a_contract_without_a_freeze_quantity_has_none() {
        let read = read_contracts(&SHARE_LINE.replace("|67662|", "|0|"));
        assert_eq!(read.contracts[0].sizes.freeze(), None);
    }
}
