//! Positions of the days before today (rules 12 to 14). The broker's list of positions holds what the account has now;
//! without today's trades it is what the account had this morning.

use std::collections::{BTreeMap, BTreeSet};

use jiff::ToSpan;
use jiff::civil::Date;

use super::sorting::not_listed;
use crate::broker::{BrokerPositions, UnreadRow};
use crate::contract_list::ContractList;
use crate::master_file::{AccountCode, Held, TradedContract};
use crate::mirroring::{Product, Segment};
use crate::trading_days::TradingDays;

/// The account's F&O positions now, as the broker lists them. Shares are left out: the list does not hold those of
/// earlier days (rule 14).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BrokerHolds {
    pub units: BTreeMap<(TradedContract, Product), i64>,
    pub not_read: Vec<UnreadRow>,
    /// Some row of these segments cannot be read at all, so a contract that seems gone may be in it.
    pub is_part_unreadable: bool,
}

pub fn broker_holds(
    list: &BrokerPositions,
    account: &AccountCode,
    segments: &BTreeSet<Segment>,
    contracts: &ContractList,
) -> BrokerHolds {
    let is_wanted = |segment: Segment| !segment.is_cash() && segments.contains(&segment);
    // A row that does not even say its segment may be one of these.
    let not_read: Vec<_> = list.unread.iter().filter(|row| row.segment.is_none_or(is_wanted)).cloned().collect();
    let mut holds = BrokerHolds { is_part_unreadable: !not_read.is_empty(), not_read, ..BrokerHolds::default() };
    let rows = list.positions.iter().filter(|row| account.is(&row.account) && is_wanted(row.segment));
    for row in rows.filter(|row| row.units != 0) {
        match contracts.numbered(row.segment, row.number) {
            Some(listed) => *holds.units.entry((listed.contract.clone(), row.product)).or_default() += row.units,
            None => holds.not_read.push(UnreadRow {
                trade_id: None,
                segment: Some(row.segment),
                number: Some(row.number),
                why: not_listed(row.number),
            }),
        }
    }
    holds
}

/// A contract of which the app and the broker know different positions from earlier days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierDifference {
    pub contract: TradedContract,
    pub product: Product,
    pub app: i64,
    pub broker: i64,
}

impl EarlierDifference {
    /// What is added to the app's count when the broker is right.
    pub fn change(&self) -> i64 {
        self.broker - self.app
    }
}

/// The F&O contracts whose earlier position is not the same at the broker. `app` is what the app counts, today's trades
/// included.
pub fn earlier_differences(holds: &BrokerHolds, app: &[Held]) -> Vec<EarlierDifference> {
    let mut earlier: BTreeMap<(TradedContract, Product), (i64, i64)> =
        holds.units.iter().map(|(held, units)| (held.clone(), (0, *units))).collect();
    for row in app.iter().filter(|row| !row.contract.segment.is_cash()) {
        let (app, broker) = earlier.entry((row.contract.clone(), row.product)).or_default();
        *app = row.earlier_days;
        *broker -= row.bought_today - row.sold_today;
    }
    earlier
        .into_iter()
        .filter(|(_, (app, broker))| app != broker)
        .map(|((contract, product), (app, broker))| EarlierDifference { contract, product, app, broker })
        .collect()
}

/// What two looks at the broker's positions, one after the other, say together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    Same,
    /// The differences are real: a person decides.
    Different,
    /// A trade between reading the trades and reading the positions looks like a difference too, but only once.
    LookAgain,
}

pub fn settle(before: Option<&[EarlierDifference]>, now: &[EarlierDifference]) -> Settled {
    if now.is_empty() {
        Settled::Same
    } else if before == Some(now) {
        Settled::Different
    } else {
        Settled::LookAgain
    }
}

/// The first trading day before today of which trades may be missing in the app: then a person confirms the shares (rule
/// 14). `read_to_end` is the last trading day whose list was read after its end; at a set-up it is the one before.
pub fn missed_since(read_to_end: Date, today: Date, days: &TradingDays) -> Option<Date> {
    let last = days.session_of(today.yesterday().ok()?);
    read_to_end.series(1.day()).skip(1).take_while(|day| *day <= last).find(|day| days.is_trading_day(*day))
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use rust_decimal::Decimal;

    use super::super::testing::{ACCOUNT, NIFTY, NIFTY_FUTURE, RELIANCE, contracts};
    use super::*;
    use crate::broker::BrokerPosition;

    fn position((segment, number): (Segment, u64), product: Product, units: i64) -> BrokerPosition {
        let account = ACCOUNT.to_owned();
        let average_price = Decimal::from(200);
        BrokerPosition { account, segment, number, product, units, average_price, result_today: None }
    }

    fn holds(positions: Vec<BrokerPosition>) -> BrokerHolds {
        let list = BrokerPositions { positions, ..BrokerPositions::default() };
        let segments = Segment::ALL.into_iter().collect();
        broker_holds(&list, &AccountCode::parse(ACCOUNT).unwrap(), &segments, &contracts())
    }

    fn held((segment, number): (Segment, u64), product: Product, [earlier, bought, sold]: [i64; 3]) -> Held {
        Held {
            contract: contracts().numbered(segment, number).unwrap().contract.clone(),
            product,
            from: BTreeSet::new(),
            earlier_days: earlier,
            bought_today: bought,
            sold_today: sold,
            last_trade: None,
        }
    }

    fn numbers(differences: &[EarlierDifference]) -> Vec<(String, Product, i64, i64)> {
        differences.iter().map(|d| (d.contract.to_string(), d.product, d.app, d.broker)).collect()
    }

    #[test]
    fn rule_12_at_the_set_up_the_earlier_positions_are_the_brokers_without_todays_trades() {
        let holds = holds(vec![position(NIFTY, Product::Nrml, 195), position(NIFTY_FUTURE, Product::Nrml, -65)]);
        let app = [held(NIFTY, Product::Nrml, [0, 130, 65])];
        let found = earlier_differences(&holds, &app);
        assert_eq!(
            numbers(&found),
            [
                ("NIFTY 29 Dec 2026 FUT".to_owned(), Product::Nrml, 0, -65),
                ("NIFTY 29 Dec 2026 26000 CE".to_owned(), Product::Nrml, 0, 130),
            ]
        );
        assert_eq!(found[1].change(), 130);
    }

    #[test]
    fn rule_13_the_same_positions_go_on_by_themselves_whatever_was_traded_today() {
        let holds = holds(vec![position(NIFTY, Product::Nrml, 195), position(NIFTY_FUTURE, Product::Mis, 65)]);
        let app = [
            held(NIFTY, Product::Nrml, [130, 130, 65]),
            held(NIFTY_FUTURE, Product::Mis, [0, 65, 0]),
            held(NIFTY_FUTURE, Product::Nrml, [65, 0, 65]),
        ];
        assert_eq!(earlier_differences(&holds, &app), []);
    }

    #[test]
    fn rule_13_a_position_only_one_of_them_knows_is_a_difference_for_each_way_of_holding() {
        let holds = holds(vec![position(NIFTY, Product::Mis, 65)]);
        let app = [held(NIFTY, Product::Nrml, [65, 0, 0])];
        let words = "NIFTY 29 Dec 2026 26000 CE".to_owned();
        assert_eq!(
            numbers(&earlier_differences(&holds, &app)),
            [(words.clone(), Product::Nrml, 65, 0), (words, Product::Mis, 0, 65)]
        );
    }

    #[test]
    fn rule_13_a_difference_counts_only_when_two_looks_find_the_same() {
        let look = |units| earlier_differences(&holds(vec![position(NIFTY, Product::Nrml, units)]), &[]);
        assert_eq!(settle(None, &look(65)), Settled::LookAgain);
        assert_eq!(settle(Some(&look(130)), &look(65)), Settled::LookAgain);
        assert_eq!(settle(Some(&look(65)), &look(65)), Settled::Different);
        assert_eq!(settle(Some(&look(65)), &look(0)), Settled::Same);
    }

    #[test]
    fn rule_14_shares_are_not_compared_with_the_brokers_list() {
        let holds = holds(vec![position(RELIANCE, Product::Cnc, 40)]);
        assert!(holds.units.is_empty());
        assert_eq!(earlier_differences(&holds, &[held(RELIANCE, Product::Cnc, [250, 0, 0])]), []);
    }

    #[test]
    fn rule_14_a_person_confirms_the_shares_only_after_a_missed_trading_day() {
        let days = TradingDays::default();
        let (thursday, friday, monday) = (date(2026, 12, 17), date(2026, 12, 18), date(2026, 12, 21));
        let missed = |read_to_end, today| missed_since(read_to_end, today, &days);
        assert_eq!(missed(friday, monday), None, "a weekend is no missed day");
        assert_eq!(missed(thursday, monday), Some(friday));
        assert_eq!(missed(thursday, date(2026, 12, 23)), Some(friday), "the first of several");
        assert_eq!(missed(friday, friday), None, "today is still going on");
        assert_eq!(missed(thursday, friday), None);
        assert_eq!(missed(date(2026, 12, 30), monday), None, "the PC's clock was set back");
    }

    #[test]
    fn a_position_of_another_account_does_not_count_and_an_unknown_contract_is_told() {
        let mut other = position(NIFTY, Product::Nrml, 65);
        other.account = "SOMEONE".to_owned();
        let closed = position((Segment::NseFo, 98), Product::Nrml, 0);
        let holds = holds(vec![other, closed, position((Segment::NseFo, 99), Product::Nrml, 65)]);
        assert!(holds.units.is_empty());
        assert_eq!(holds.not_read.len(), 1);
        assert_eq!(holds.not_read[0].why, "Contract number 99 is not in today's contract list");
        assert!(!holds.is_part_unreadable);
    }

    #[test]
    fn rule_13_a_row_that_cannot_be_read_matters_only_in_the_segments_that_are_compared() {
        let holds = |segment| {
            let row = UnreadRow { trade_id: None, segment, number: None, why: "No quantity".to_owned() };
            let list = BrokerPositions { unread: vec![row], ..BrokerPositions::default() };
            let chosen = BTreeSet::from([Segment::NseFo, Segment::NseCash]);
            let holds = broker_holds(&list, &AccountCode::parse(ACCOUNT).unwrap(), &chosen, &contracts());
            (holds.is_part_unreadable, holds.not_read.len())
        };
        assert_eq!(holds(Some(Segment::NseFo)), (true, 1));
        assert_eq!(holds(None), (true, 1), "it may be one of them");
        assert_eq!(holds(Some(Segment::BseFo)), (false, 0), "not chosen");
        assert_eq!(holds(Some(Segment::NseCash)), (false, 0), "shares are not compared");
    }
}
