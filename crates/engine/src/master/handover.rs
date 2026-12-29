//! What mirroring gets from a master: the trades it was not given yet, with the position they start from (brief of part
//! 5, rules 3, 7 and 16).

use std::collections::BTreeMap;

use domain::corrections::NetPosition;
use domain::master_file::{Adjustment, FileTrade, TradedContract, is_still_held};
use domain::mirroring::{MasterPosition, MasterTrade, Product};
use jiff::Timestamp;
use jiff::civil::Date;

use super::Master;
use super::account::state::Account;
use super::book::Counted;
use super::state::State;
use super::take_over::net;
use super::view::moment;

/// One trade to mirror.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NewTrade {
    pub id: i64,
    pub trade: FileTrade,
    pub at: Timestamp,
    pub read_at: Timestamp,
}

/// The new trades in one contract and one way of holding it, oldest first.
#[derive(Debug, Clone)]
pub(crate) struct NewTrades {
    pub contract: TradedContract,
    pub product: Product,
    /// The master's position before them.
    pub position: MasterPosition,
    pub trades: Vec<NewTrade>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Handover {
    /// Contracts whose position changed when a file was counted again.
    pub recounted: Vec<TradedContract>,
    pub new: Vec<NewTrades>,
    /// The numbers of every trade in here, in both kinds of file. Given back with [`Master::passed_on`].
    pub ids: Vec<i64>,
}

impl Handover {
    pub fn is_empty(&self) -> bool {
        self.recounted.is_empty() && self.ids.is_empty()
    }
}

/// A trade as the rules count it. A file without order numbers makes every trade an order of its own.
pub(crate) fn as_step(trade: &NewTrade) -> MasterTrade {
    MasterTrade {
        order: trade.trade.order.clone().unwrap_or_else(|| format!("trade {}", trade.id)),
        side: trade.trade.side,
        units: trade.trade.units,
    }
}

/// What a look at the clients needs of their master, all of one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Followed {
    /// With every trade that was read, as the broker should have it too.
    pub counted: Vec<NetPosition>,
    /// What mirroring works with: without the trades it did not get yet, and shares never below zero in between. Only
    /// with these numbers is a client compared.
    pub positions: Vec<NetPosition>,
    /// Contracts with trades that mirroring gets at its next look.
    pub new: Vec<TradedContract>,
}

impl Master {
    /// See [`Followed`].
    pub(crate) async fn followed(&self, today: Date) -> Followed {
        let state = self.shared.state.lock().await;
        let counted = state.counted();
        Followed {
            counted: net(&state, &counted, &self.now()),
            positions: positions(&state.book.adjustments, &counted, today, self.shared.days.session_of(today)),
            new: of(&state, today).new.into_iter().map(|new| new.contract).collect(),
        }
    }

    /// What mirroring did not get yet. Nothing changes until [`Master::passed_on`].
    pub(crate) async fn handover(&self, today: Date) -> Handover {
        of(&*self.shared.state.lock().await, today)
    }

    /// Mirroring saved what it got.
    pub(crate) async fn passed_on(&self, handover: &Handover) {
        let mut state = self.shared.state.lock().await;
        state.passed_on(&handover.ids.iter().copied().collect());
        let known = handover.recounted.len().min(state.recounted.len());
        state.recounted.drain(..known);
    }

    /// The position in one contract, as mirroring knows it.
    pub(crate) async fn position(&self, contract: &TradedContract, product: Product, today: Date) -> i64 {
        let state = self.shared.state.lock().await;
        let counted = state.counted();
        position(&state.book.adjustments, &sorted(&counted), contract, product, today, |one| one.is_passed_on()).net()
    }
}

/// The position in every contract that did not expire before `last_session`, as mirroring knows it. Flat ones are left
/// out.
fn positions(adjustments: &[Adjustment], counted: &[Counted<'_>], today: Date, last_session: Date) -> Vec<NetPosition> {
    let mut trades: BTreeMap<(&TradedContract, Product), Vec<&Counted<'_>>> = BTreeMap::new();
    for one in sorted(counted) {
        trades.entry((&one.trade.trade.contract, one.trade.trade.product)).or_default().push(one);
    }
    for one in adjustments {
        trades.entry((&one.contract, one.product)).or_default();
    }
    let is_there = |contract: &TradedContract| contract.expiry().is_none_or(|expiry| expiry >= last_session);
    let of_it =
        trades.into_iter().filter(|((contract, _), _)| is_there(contract)).map(|((contract, product), trades)| {
            let units = position(adjustments, &trades, contract, product, today, |one| one.is_passed_on()).net();
            NetPosition { contract: contract.clone(), product, units }
        });
    of_it.filter(|row| row.units != 0).collect()
}

fn sorted<'c, 'b>(counted: &'c [Counted<'b>]) -> Vec<&'c Counted<'b>> {
    let mut sorted: Vec<_> = counted.iter().collect();
    sorted.sort_by_key(|one| (one.trade.trade.at, one.trade.id));
    sorted
}

fn of(state: &State, today: Date) -> Handover {
    // Trades of an XTS account can wait for a person; those of a file never do.
    let waiting = state.account.as_ref().map(Account::waiting);
    let may_pass_on = |trade: &FileTrade| {
        waiting.as_ref().is_none_or(|waiting| waiting.may_pass_on(&trade.contract, trade.product, today))
    };
    let (ids, new) = not_passed_on(&state.counted(), &state.book.adjustments, may_pass_on, today);
    Handover { recounted: state.recounted.clone(), new, ids }
}

/// The numbers of the trades that go to mirroring now, and the changes they make. An intraday trade that waited until the
/// next day makes none: the broker closed its position.
fn not_passed_on(
    counted: &[Counted<'_>],
    adjustments: &[Adjustment],
    may_pass_on: impl Fn(&FileTrade) -> bool,
    today: Date,
) -> (Vec<i64>, Vec<NewTrades>) {
    let sorted = sorted(counted);
    let mut ids = Vec::new();
    let mut new: BTreeMap<(&TradedContract, Product), Vec<NewTrade>> = BTreeMap::new();
    for one in sorted.iter().filter(|one| one.is_passed_on() || may_pass_on(&one.trade.trade)) {
        let places = [Some(one.trade), one.twin];
        ids.extend(places.into_iter().flatten().filter(|place| !place.is_passed_on).map(|place| place.id));
        let trade = &one.trade.trade;
        if one.is_passed_on() || !is_still_held(trade.product, trade.at.date(), today) {
            continue;
        }
        new.entry((&trade.contract, trade.product)).or_default().push(NewTrade {
            id: one.trade.id,
            trade: trade.clone(),
            at: moment(trade.at),
            read_at: one.trade.read_at,
        });
    }
    let count = |(contract, product): (&TradedContract, Product), too: &[NewTrade]| {
        let is_in = |one: &Counted<'_>| one.is_passed_on() || too.iter().any(|other| other.id == one.trade.id);
        position(adjustments, &sorted, contract, product, today, is_in)
    };
    let new = new.into_iter().map(|(of, mut trades)| {
        let mut position = count(of, &[]);
        if of.1 == Product::Cnc && after(&position, &trades) != count(of, &trades).net() {
            // Shares never count below zero, so a person's change between these trades cannot come before all of them.
            // The older ones were in the count that the person changed: they are no change of today.
            let of_it = adjustments.iter().filter(|one| (&one.contract, one.product) == of);
            let changed = of_it.map(|one| one.day).max();
            let newer = trades.partition_point(|one| changed.is_some_and(|day| one.trade.at.date() < day));
            let newer = trades.split_off(newer);
            position = count(of, &trades);
            trades = newer;
        }
        NewTrades { contract: of.0.clone(), product: of.1, position, trades }
    });
    (ids, new.filter(|one| !one.trades.is_empty()).collect())
}

/// The position after these trades of shares.
fn after(position: &MasterPosition, trades: &[NewTrade]) -> i64 {
    let mut position = position.clone();
    for trade in trades {
        position.apply(&as_step(trade), Product::Cnc);
    }
    position.net()
}

/// The position that the trades `is_in` make. A change without a trade is about the days before its own, so it comes
/// before the trades of its day: shares sold beyond the count must not swallow a part of it.
fn position(
    adjustments: &[Adjustment],
    sorted: &[&Counted<'_>],
    contract: &TradedContract,
    product: Product,
    today: Date,
    is_in: impl Fn(&Counted<'_>) -> bool,
) -> MasterPosition {
    let is_of_it =
        |of: (&TradedContract, Product), day: Date| of == (contract, product) && is_still_held(product, day, today);
    let adjusted = adjustments.iter().filter(|one| is_of_it((&one.contract, one.product), one.day));
    let mut adjusted: Vec<_> = adjusted.map(|one| (one.day, one.units)).collect();
    adjusted.sort_by_key(|(day, _)| *day);
    let mut adjusted = adjusted.into_iter().peekable();
    let mut position = MasterPosition::default();
    for one in sorted.iter().filter(|one| is_in(one)) {
        let trade = &one.trade.trade;
        if is_of_it((&trade.contract, trade.product), trade.at.date()) {
            while let Some((_, units)) = adjusted.next_if(|(day, _)| *day <= trade.at.date()) {
                position.adjust(units, product);
            }
            let new =
                NewTrade { id: one.trade.id, trade: trade.clone(), at: moment(trade.at), read_at: one.trade.read_at };
            position.apply(&as_step(&new), product);
        }
    }
    adjusted.for_each(|(_, units)| position.adjust(units, product));
    position
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use domain::master_file::{AdjustedBy, FileKind, Kind};
    use domain::mirroring::{Segment, Side};
    use jiff::civil::date;
    use rust_decimal::Decimal;

    use super::super::book::{Book, BookTrade, FileId};
    use super::*;

    fn trade(id: i64, side: Side, units: i64, minute: i8) -> BookTrade {
        let day = date(2026, 12, 28);
        BookTrade {
            id,
            line: id.unsigned_abs(),
            read_at: Timestamp::UNIX_EPOCH,
            trade: FileTrade {
                number: Some(id.to_string()),
                order: None,
                contract: TradedContract {
                    segment: Segment::NseFo,
                    symbol: "NIFTY".into(),
                    kind: Kind::Future { expiry: date(2026, 12, 29) },
                },
                product: Product::Nrml,
                side,
                units,
                price: Decimal::ONE_HUNDRED,
                at: day.at(10, minute, 0, 0),
            },
            is_passed_on: false,
        }
    }

    #[test]
    fn a_trade_is_handed_over_once_although_it_stands_in_both_files() {
        let file = |kind| FileId { kind, segment: Segment::NseFo, day: date(2026, 12, 28) };
        let mut book = Book::default();
        book.add(file(FileKind::Gets), vec![trade(1, Side::Buy, 130, 0)]);
        let counted = |book: &Book| -> Vec<(i64, bool)> {
            book.counted(|_| Some(date(2026, 12, 1))).iter().map(|one| (one.trade.id, one.is_passed_on())).collect()
        };
        assert_eq!(counted(&book), [(1, false)]);
        book.passed_on(&HashSet::from([1]));
        // XTS writes the same trade later, under the same number.
        let same = BookTrade { id: 2, ..trade(1, Side::Buy, 130, 0) };
        book.add(file(FileKind::Xts), vec![same, trade(3, Side::Buy, 65, 5)]);
        assert_eq!(counted(&book), [(2, true), (3, false)]);
    }

    /// Trades of one contract, all given to mirroring or none, and changes of its count.
    fn of_one_contract(
        product: Product,
        trades: &[(Side, i64, Date)],
        is_passed_on: bool,
        adjustments: &[(i64, Date)],
    ) -> (Vec<BookTrade>, Vec<Adjustment>) {
        let place = |(id, (side, units, day)): (i64, &(Side, i64, Date))| {
            let mut one = BookTrade { is_passed_on, ..trade(id, *side, *units, 0) };
            (one.trade.product, one.trade.at) = (product, day.at(10, 0, 0, 0));
            one
        };
        let trades: Vec<BookTrade> = (1..).zip(trades).map(place).collect();
        let contract = &trades[0].trade.contract;
        let change =
            |&(units, day)| Adjustment { contract: contract.clone(), product, units, day, by: AdjustedBy::Account };
        let adjustments = adjustments.iter().map(change).collect();
        (trades, adjustments)
    }

    fn counted(trades: &[BookTrade]) -> Vec<Counted<'_>> {
        trades.iter().map(|one| Counted { files: &[], kind: None, trade: one, twin: None }).collect()
    }

    /// Of trades that were all given to mirroring, held so.
    fn net(product: Product, trades: &[(Side, i64, Date)], adjustments: &[(i64, Date)], today: Date) -> i64 {
        let (trades, adjustments) = of_one_contract(product, trades, true, adjustments);
        position(&adjustments, &sorted(&counted(&trades)), &trades[0].trade.contract, product, today, |_| true).net()
    }

    /// Of trades that waited until today: the position they start from, and the units of each one that is new. Before them
    /// mirroring got a purchase of `held`.
    fn new(
        (product, held): (Product, i64),
        trades: &[(Side, i64, Date)],
        adjustments: &[(i64, Date)],
        today: Date,
    ) -> Vec<(i64, Vec<i64>)> {
        let (mut trades, adjustments) = of_one_contract(product, trades, false, adjustments);
        let (ids, _) = not_passed_on(&counted(&trades), &adjustments, |_| true, today);
        assert_eq!(ids.len(), trades.len(), "none of them comes again");
        let mut first = BookTrade { id: 99, is_passed_on: true, ..trades[0].clone() };
        (first.trade.side, first.trade.units, first.trade.at) = (Side::Buy, held, date(2026, 12, 24).at(10, 0, 0, 0));
        trades.push(first);
        let (_, new) = not_passed_on(&counted(&trades), &adjustments, |_| true, today);
        let units = |one: &NewTrade| one.trade.side.signed(one.trade.units);
        new.iter().map(|one| (one.position.net(), one.trades.iter().map(units).collect())).collect()
    }

    #[test]
    fn part_8_an_intraday_trade_that_waited_until_the_next_day_reaches_no_client() {
        let (monday, tuesday) = (date(2026, 12, 28), date(2026, 12, 29));
        let trades = [(Side::Sell, 130, monday), (Side::Buy, 65, tuesday)];
        assert_eq!(new((Product::Mis, 0), &trades, &[], tuesday), [(0, vec![65])]);
        assert_eq!(new((Product::Mis, 0), &trades[..1], &[], tuesday), [], "alone it is over too");
        assert_eq!(new((Product::Nrml, 0), &trades, &[], tuesday), [(0, vec![-130, 65])], "this one is still held");
    }

    #[test]
    fn part_8_shares_that_waited_until_a_person_counted_them_from_zero_are_not_bought() {
        let (monday, tuesday) = (date(2026, 12, 28), date(2026, 12, 29));
        let trades = [(Side::Buy, 100, monday), (Side::Buy, 40, tuesday)];
        assert_eq!(new((Product::Cnc, 0), &trades, &[(-100, tuesday)], tuesday), [(0, vec![40])]);
        assert_eq!(new((Product::Cnc, 0), &trades[..1], &[(-100, tuesday)], tuesday), [], "nothing is new then");
        assert_eq!(new((Product::Cnc, 0), &trades, &[], tuesday), [(0, vec![100, 40])], "without a change both are");
    }

    #[test]
    fn part_8_a_sale_that_waited_until_a_person_changed_the_count_still_reaches_the_clients() {
        let (monday, tuesday) = (date(2026, 12, 28), date(2026, 12, 29));
        let sale = [(Side::Sell, 60, monday)];
        assert_eq!(new((Product::Cnc, 100), &sale, &[(-40, tuesday)], tuesday), [(60, vec![-60])]);
        assert_eq!(new((Product::Nrml, 100), &sale, &[(-40, tuesday)], tuesday), [(60, vec![-60])]);
    }

    #[test]
    fn part_8_an_intraday_position_that_the_broker_closed_leaves_nothing_the_next_day() {
        let (monday, tuesday) = (date(2026, 12, 28), date(2026, 12, 29));
        let left_open = [(Side::Buy, 65, monday)];
        assert_eq!(net(Product::Mis, &left_open, &[(-65, monday)], tuesday), 0);
        assert_eq!(net(Product::Mis, &left_open, &[(130, tuesday)], tuesday), 130, "the broker names it today");
        assert_eq!(net(Product::Nrml, &left_open, &[(130, monday)], tuesday), 195);
    }

    #[test]
    fn part_8_shares_that_count_from_zero_again_are_bought_from_zero_in_any_number_of_trades() {
        let (monday, tuesday) = (date(2026, 12, 28), date(2026, 12, 29));
        let trades = [(Side::Buy, 100, monday), (Side::Buy, 150, monday), (Side::Buy, 40, tuesday)];
        assert_eq!(net(Product::Cnc, &trades, &[(-250, tuesday)], tuesday), 40);
        assert_eq!(net(Product::Cnc, &trades[..2], &[(-250, tuesday)], tuesday), 0);
    }
}
