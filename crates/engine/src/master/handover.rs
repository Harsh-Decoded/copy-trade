//! What mirroring gets from a master: the trades it was not given yet, with the position they start from (brief of part
//! 5, rules 3, 7 and 16).

use std::collections::BTreeMap;

use domain::master_file::{FileTrade, TradedContract};
use domain::mirroring::{MasterPosition, MasterTrade, Product};
use jiff::Timestamp;
use jiff::civil::Date;

use super::Master;
use super::book::Counted;
use super::state::State;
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

impl Master {
    /// What mirroring did not get yet. Nothing changes until [`Master::passed_on`].
    pub(crate) async fn handover(&self, today: Date) -> Handover {
        of(&*self.shared.state.lock().await, today)
    }

    /// Mirroring saved what it got.
    pub(crate) async fn passed_on(&self, handover: &Handover) {
        let mut state = self.shared.state.lock().await;
        state.book.passed_on(&handover.ids.iter().copied().collect());
        let known = handover.recounted.len().min(state.recounted.len());
        state.recounted.drain(..known);
    }

    /// The position in one contract, as mirroring knows it.
    pub(crate) async fn position(&self, contract: &TradedContract, product: Product, today: Date) -> i64 {
        let state = self.shared.state.lock().await;
        let counted = state.book.counted(|kind| state.counts_from(kind));
        position(&state, &sorted(&counted), contract, product, today).net()
    }
}

fn sorted<'c, 'b>(counted: &'c [Counted<'b>]) -> Vec<&'c Counted<'b>> {
    let mut sorted: Vec<_> = counted.iter().collect();
    sorted.sort_by_key(|one| (one.trade.trade.at, one.trade.id));
    sorted
}

fn of(state: &State, today: Date) -> Handover {
    let counted = state.book.counted(|kind| state.counts_from(kind));
    let sorted = sorted(&counted);
    let mut handover = Handover { recounted: state.recounted.clone(), ..Handover::default() };
    let mut new: BTreeMap<(&TradedContract, Product), Vec<NewTrade>> = BTreeMap::new();
    for one in &sorted {
        let places = [Some(one.trade), one.twin];
        handover.ids.extend(places.into_iter().flatten().filter(|place| !place.is_passed_on).map(|place| place.id));
        if one.is_passed_on() {
            continue;
        }
        let trade = &one.trade.trade;
        new.entry((&trade.contract, trade.product)).or_default().push(NewTrade {
            id: one.trade.id,
            trade: trade.clone(),
            at: moment(trade.at),
            read_at: one.trade.read_at,
        });
    }
    handover.new = new
        .into_iter()
        .map(|((contract, product), trades)| NewTrades {
            contract: contract.clone(),
            product,
            position: position(state, &sorted, contract, product, today),
            trades,
        })
        .collect();
    handover
}

/// The position that the trades given to mirroring make. The broker closes intraday positions, so only today's count.
fn position(
    state: &State,
    sorted: &[&Counted<'_>],
    contract: &TradedContract,
    product: Product,
    today: Date,
) -> MasterPosition {
    let adjusted = state.book.adjustments.iter();
    let adjusted = adjusted.filter(|one| one.contract == *contract && one.product == product).map(|one| one.units);
    let mut position = MasterPosition::starting_at(adjusted.sum());
    for one in sorted.iter().filter(|one| one.is_passed_on()) {
        let trade = &one.trade.trade;
        if trade.contract == *contract
            && trade.product == product
            && (product != Product::Mis || trade.at.date() == today)
        {
            let new =
                NewTrade { id: one.trade.id, trade: trade.clone(), at: moment(trade.at), read_at: one.trade.read_at };
            position.apply(&as_step(&new), product);
        }
    }
    position
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use domain::master_file::{FileKind, Kind};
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
}
