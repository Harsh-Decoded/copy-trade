//! What each row of the broker's list of today's trades is (rules 7 to 11). The broker sends the whole list every time.

use std::collections::{BTreeSet, HashMap, HashSet};

use jiff::civil::Date;
use rust_decimal::Decimal;

use crate::broker::{BrokerTrade, BrokerTrades, UnreadRow};
use crate::contract_list::{ContractList, ListedContract};
use crate::master_file::{AccountCode, FileTrade, TradedContract};
use crate::mirroring::{Segment, Side};

/// What tells one trade of a day from every other: the exchange numbers trades within a contract and side.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TradeKey {
    pub contract: TradedContract,
    pub side: Side,
    pub number: String,
}

impl TradeKey {
    /// None for a trade without a number, which only files have.
    pub fn of(trade: &FileTrade) -> Option<Self> {
        Some(Self { contract: trade.contract.clone(), side: trade.side, number: trade.number.clone()? })
    }
}

/// What a list is read with.
#[derive(Debug, Clone, Copy)]
pub struct Reading<'r> {
    pub account: &'r AccountCode,
    /// The segments that a person chose; the others count like those the app does not know.
    pub segments: &'r BTreeSet<Segment>,
    pub today: Date,
    pub contracts: &'r ContractList,
    /// How the tag of every order of this app starts.
    pub app_tag: &'r str,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sorted {
    /// The master's trades that were not counted yet.
    pub new_trades: Vec<FileTrade>,
    /// Every trade of the master that stands in the list, counted before or not.
    pub in_list: HashSet<TradeKey>,
    pub not_read: Vec<UnreadRow>,
    /// Trades that wait because the contracts of their segment are not loaded yet.
    pub without_contracts: u64,
    pub of_other_accounts: u64,
    pub of_other_segments: u64,
    pub of_other_days: u64,
    pub from_this_app: u64,
}

impl Sorted {
    /// Takes a trade of the master that could be read. The first numbers of a trade stay.
    fn take(&mut self, row: &BrokerTrade, trade: FileTrade, known: &mut HashMap<TradeKey, (i64, Decimal)>) {
        let key = TradeKey { contract: trade.contract.clone(), side: row.side, number: row.trade_id.clone() };
        self.in_list.insert(key.clone());
        let numbers = (trade.units, trade.price);
        match known.get(&key) {
            None => {
                known.insert(key, numbers);
                self.new_trades.push(trade);
            }
            Some(before) if *before == numbers => {}
            Some((units, price)) => {
                let (now_units, now_price) = numbers;
                let why = format!("The broker now says {now_units} at {now_price}, the app counted {units} at {price}");
                self.not_read.push(unread(row, why));
            }
        }
    }
}

/// Sorts a whole list. `counted` are the trades of today that count already.
pub fn sort<'t>(
    list: &BrokerTrades,
    reading: &Reading<'_>,
    counted: impl IntoIterator<Item = &'t FileTrade>,
) -> Sorted {
    let mut known: HashMap<TradeKey, (i64, Decimal)> =
        counted.into_iter().filter_map(|trade| Some((TradeKey::of(trade)?, (trade.units, trade.price)))).collect();
    let mut sorted = Sorted { of_other_segments: list.other_segments, ..Sorted::default() };
    for row in &list.unread {
        match row.segment {
            Some(segment) if !reading.segments.contains(&segment) => sorted.of_other_segments += 1,
            _ => sorted.not_read.push(row.clone()),
        }
    }
    for row in &list.trades {
        if !reading.account.is(&row.account) {
            sorted.of_other_accounts += 1;
        } else if !reading.segments.contains(&row.segment) {
            sorted.of_other_segments += 1;
        } else if row.at.date() != reading.today {
            sorted.of_other_days += 1;
        } else if !reading.app_tag.is_empty() && row.tag.starts_with(reading.app_tag) {
            sorted.from_this_app += 1;
        } else if !reading.contracts.has(row.segment) {
            sorted.without_contracts += 1;
        } else {
            match trade(row, reading.contracts) {
                Ok(trade) => sorted.take(row, trade, &mut known),
                Err(why) => sorted.not_read.push(unread(row, why)),
            }
        }
    }
    sorted
}

fn unread(row: &BrokerTrade, why: String) -> UnreadRow {
    UnreadRow { trade_id: Some(row.trade_id.clone()), segment: Some(row.segment), number: Some(row.number), why }
}

/// The trade in the shape in which files give it, or why it cannot count (rule 11).
fn trade(row: &BrokerTrade, contracts: &ContractList) -> Result<FileTrade, String> {
    let ListedContract { contract, sizes, .. } =
        contracts.numbered(row.segment, row.number).ok_or_else(|| not_listed(row.number))?;
    if row.units <= 0 {
        return Err(format!("Quantity “{}” is not above zero", row.units));
    }
    if row.price <= Decimal::ZERO {
        return Err(format!("Price “{}” is not above zero", row.price));
    }
    // A broker that writes lots where this app expects units shows here, before anything is mirrored.
    if row.units % sizes.lot() != 0 {
        return Err(format!("Quantity {} is no whole number of lots of {}", row.units, sizes.lot()));
    }
    Ok(FileTrade {
        number: Some(row.trade_id.clone()),
        order: (!row.order_id.is_empty()).then(|| row.order_id.clone()),
        contract: contract.clone(),
        product: row.product,
        side: row.side,
        units: row.units,
        price: row.price.normalize(),
        at: row.at,
    })
}

pub(super) fn not_listed(number: u64) -> String {
    format!("Contract number {number} is not in today's contract list")
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::super::testing::{self, ACCOUNT, NIFTY, RELIANCE, TODAY, broker_trade, contracts};
    use super::*;
    use crate::mirroring::Product;

    const APP_TAG: &str = "AB";

    fn read(list: &BrokerTrades, counted: &[FileTrade]) -> Sorted {
        let (account, contracts) = (AccountCode::parse(ACCOUNT).unwrap(), contracts());
        let segments = Segment::ALL.into_iter().collect();
        let reading =
            Reading { account: &account, segments: &segments, today: TODAY, contracts: &contracts, app_tag: APP_TAG };
        sort(list, &reading, counted)
    }

    fn list(trades: Vec<BrokerTrade>) -> BrokerTrades {
        BrokerTrades { trades, ..BrokerTrades::default() }
    }

    #[test]
    fn rule_7_each_trade_counts_once_although_the_whole_list_comes_every_second() {
        let first = list(vec![broker_trade("1", NIFTY, 130), broker_trade("2", NIFTY, 65)]);
        let counted = read(&first, &[]).new_trades;
        assert_eq!(counted.iter().map(|trade| trade.units).collect::<Vec<_>>(), [130, 65]);
        assert!(read(&first, &counted).new_trades.is_empty(), "read again, also after a restart");
        let mut longer = first.clone();
        longer.trades.push(broker_trade("3", NIFTY, 65));
        longer.trades.push(broker_trade("3", NIFTY, 65));
        let later = read(&longer, &counted);
        assert_eq!(later.new_trades.len(), 1, "one trade although it stands there twice");
        assert_eq!((later.new_trades[0].number.as_deref(), later.in_list.len()), (Some("3"), 3));
    }

    #[test]
    fn rule_7_the_same_number_in_another_contract_or_side_is_another_trade() {
        let mut sale = broker_trade("1", NIFTY, 65);
        sale.side = Side::Sell;
        let sorted = read(&list(vec![broker_trade("1", NIFTY, 65), sale, broker_trade("1", RELIANCE, 65)]), &[]);
        assert_eq!(sorted.new_trades.len(), 3);
    }

    #[test]
    fn rule_8_other_accounts_segments_and_days_are_only_a_number() {
        let mut other = broker_trade("1", NIFTY, 65);
        other.account = "SOMEONE".to_owned();
        let mut yesterday = broker_trade("2", NIFTY, 65);
        yesterday.at = date(2026, 12, 24).at(15, 0, 0, 0);
        let mut small_letters = broker_trade("3", NIFTY, 65);
        small_letters.account = ACCOUNT.to_ascii_lowercase();
        let answer = BrokerTrades { other_segments: 4, ..list(vec![other, yesterday, small_letters]) };
        let sorted = read(&answer, &[]);
        assert_eq!((sorted.of_other_accounts, sorted.of_other_days, sorted.of_other_segments), (1, 1, 4));
        assert_eq!((sorted.new_trades.len(), sorted.not_read.len()), (1, 0));
    }

    #[test]
    fn rule_8_a_segment_that_was_not_chosen_does_not_count() {
        let (account, contracts) = (AccountCode::parse(ACCOUNT).unwrap(), contracts());
        let segments = BTreeSet::from([Segment::NseFo]);
        let reading =
            Reading { account: &account, segments: &segments, today: TODAY, contracts: &contracts, app_tag: "" };
        let row = |segment| UnreadRow { trade_id: None, segment, number: None, why: "No time".to_owned() };
        let answer = BrokerTrades {
            unread: vec![row(Some(Segment::NseCash)), row(Some(Segment::NseFo)), row(None)],
            ..list(vec![broker_trade("1", NIFTY, 65), broker_trade("2", RELIANCE, 7)])
        };
        let sorted = sort(&answer, &reading, []);
        assert_eq!((sorted.new_trades.len(), sorted.of_other_segments, sorted.not_read.len()), (1, 2, 2));
    }

    #[test]
    fn rule_9_a_trade_sent_by_this_app_is_never_a_master_trade() {
        let mut own = broker_trade("1", NIFTY, 65);
        own.tag = "AB7K2M9".to_owned();
        let mut other_program = broker_trade("2", NIFTY, 65);
        other_program.tag = "XAB".to_owned();
        let sorted = read(&list(vec![own, other_program]), &[]);
        assert_eq!((sorted.from_this_app, sorted.new_trades.len()), (1, 1));
        assert_eq!(sorted.new_trades[0].number.as_deref(), Some("2"));
    }

    #[test]
    fn rule_10_the_broker_says_how_a_trade_is_held() {
        let mut intraday = broker_trade("1", NIFTY, 65);
        intraday.product = Product::Mis;
        let trades = read(&list(vec![intraday, broker_trade("2", RELIANCE, 7)]), &[]).new_trades;
        assert_eq!((trades[0].product, trades[1].product), (Product::Mis, Product::Cnc));
        assert_eq!(trades[0].contract.to_string(), "NIFTY 29 Dec 2026 26000 CE");
        assert_eq!(trades[1].contract.to_string(), "RELIANCE");
    }

    #[test]
    fn rule_11_a_trade_that_cannot_be_read_is_listed_with_the_reason() {
        let unknown = broker_trade("1", (Segment::NseFo, 99), 65);
        let part_of_a_lot = broker_trade("2", NIFTY, 2);
        let nothing = broker_trade("3", NIFTY, 0);
        let mut free = broker_trade("4", NIFTY, 65);
        free.price = Decimal::ZERO;
        let from_the_adapter = UnreadRow { trade_id: None, segment: None, number: None, why: "No time".to_owned() };
        let answer = BrokerTrades {
            unread: vec![from_the_adapter],
            ..list(vec![unknown, part_of_a_lot, nothing, free, broker_trade("5", NIFTY, 65)])
        };
        let sorted = read(&answer, &[]);
        let why: Vec<&str> = sorted.not_read.iter().map(|row| row.why.as_str()).collect();
        assert_eq!(
            why,
            [
                "No time",
                "Contract number 99 is not in today's contract list",
                "Quantity 2 is no whole number of lots of 65",
                "Quantity “0” is not above zero",
                "Price “0” is not above zero",
            ]
        );
        assert_eq!(sorted.not_read[1].trade_id.as_deref(), Some("1"));
        assert_eq!(sorted.new_trades.len(), 1, "the others still count");
    }

    #[test]
    fn rule_11_a_trade_that_comes_with_other_numbers_keeps_the_first_ones_and_is_listed() {
        let counted = read(&list(vec![broker_trade("1", NIFTY, 130)]), &[]).new_trades;
        let sorted = read(&list(vec![broker_trade("1", NIFTY, 65)]), &counted);
        assert!(sorted.new_trades.is_empty());
        assert_eq!(sorted.not_read[0].why, "The broker now says 65 at 212.4, the app counted 130 at 212.4");
        assert_eq!(sorted.in_list.len(), 1, "it is not missing");
    }

    #[test]
    fn trades_wait_for_the_contract_list_instead_of_being_unread() {
        let account = AccountCode::parse(ACCOUNT).unwrap();
        let contracts = testing::only(&[NIFTY]);
        let segments = Segment::ALL.into_iter().collect();
        let reading =
            Reading { account: &account, segments: &segments, today: TODAY, contracts: &contracts, app_tag: APP_TAG };
        let answer = list(vec![broker_trade("1", NIFTY, 65), broker_trade("2", RELIANCE, 7)]);
        let sorted = sort(&answer, &reading, []);
        assert_eq!((sorted.new_trades.len(), sorted.without_contracts, sorted.not_read.len()), (1, 1, 0));
    }
}
