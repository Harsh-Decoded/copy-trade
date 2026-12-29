//! The app's count of the master against the broker's (rules 20 to 23): older positions that no trade file holds, and
//! trades that the dealer software moved to another account.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{SignedDuration, Timestamp};

use super::FRESH_FOR;
use crate::master_file::TradedContract;
use crate::mirroring::Product;

/// The master must stand still this long before the broker's count is taken over (rule 23).
pub const STEADY_FOR: SignedDuration = SignedDuration::from_secs(15);

/// What an account holds in one contract and product; above zero bought, below zero sold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetPosition {
    pub contract: TradedContract,
    pub product: Product,
    pub units: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MasterDifference {
    pub contract: TradedContract,
    pub product: Product,
    pub counted: i64,
    pub at_broker: i64,
}

/// The positions of a master of trade files as a dealer log in reads them, again and again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MasterReading {
    positions: BTreeMap<(TradedContract, Product), i64>,
    /// Contracts of the app's count that the broker's answer says nothing about.
    not_known: BTreeSet<TradedContract>,
    pub read_at: Timestamp,
    same_since: Timestamp,
}

/// Why the broker's count is not taken over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotYet {
    #[error("The master's positions cannot be read from the broker now.")]
    NotRead,
    #[error("The master has just traded. Try again in half a minute.")]
    JustTraded,
    #[error("The numbers have changed. Look at the new ones and confirm them.")]
    Changed,
}

impl MasterReading {
    /// None for an empty answer: it can also mean that the log in may not see the master (rule 23).
    pub fn new(rows: impl IntoIterator<Item = NetPosition>, now: Timestamp, before: Option<&Self>) -> Option<Self> {
        let mut rows = rows.into_iter().filter(|row| row.units != 0).peekable();
        rows.peek()?;
        let mut positions = BTreeMap::new();
        for row in rows.filter(|row| is_compared(&row.contract)) {
            let product = row.contract.segment.product_of_files();
            *positions.entry((row.contract, product)).or_insert(0) += row.units;
        }
        positions.retain(|_, units| *units != 0);
        let same = before.filter(|before| before.positions == positions);
        let same_since = same.map_or(now, |same| same.same_since);
        Some(Self { positions, not_known: BTreeSet::new(), read_at: now, same_since })
    }

    /// Leaves out contracts whose number at the broker is not known: nothing found there does not mean nothing held.
    #[must_use]
    pub fn not_knowing(self, not_known: BTreeSet<TradedContract>) -> Self {
        Self { not_known, ..self }
    }

    pub const fn read_at(&self) -> Timestamp {
        self.read_at
    }

    pub fn is_fresh(&self, now: Timestamp) -> bool {
        now.duration_since(self.read_at) <= FRESH_FOR
    }

    /// Where the two counts differ (rule 20), in the order of the page.
    pub fn differences(&self, counted: &[NetPosition]) -> Vec<MasterDifference> {
        let mut own: BTreeMap<(&TradedContract, Product), i64> = BTreeMap::new();
        for row in counted.iter().filter(|row| is_compared(&row.contract) && !self.not_known.contains(&row.contract)) {
            *own.entry((&row.contract, row.product)).or_insert(0) += row.units;
        }
        let at_broker = self.positions.keys().map(|(contract, product)| (contract, *product));
        let keys: BTreeSet<(&TradedContract, Product)> = own.keys().copied().chain(at_broker).collect();
        keys.into_iter()
            .map(|key| MasterDifference {
                contract: key.0.clone(),
                product: key.1,
                counted: own.get(&key).copied().unwrap_or(0),
                at_broker: self.positions.get(&(key.0.clone(), key.1)).copied().unwrap_or(0),
            })
            .filter(|difference| difference.counted != difference.at_broker)
            .collect()
    }

    /// Rule 23: what a person confirmed is taken over only while it still stands and the master stands still.
    /// `last_trade_read` is when the newest trade of the master was read, from any source.
    pub fn may_take_over(
        &self,
        confirmed: &[MasterDifference],
        counted: &[NetPosition],
        last_trade_read: Option<Timestamp>,
        now: Timestamp,
    ) -> Result<(), NotYet> {
        if !self.is_fresh(now) {
            return Err(NotYet::NotRead);
        }
        let steady_since = last_trade_read.map_or(self.same_since, |read| read.max(self.same_since));
        if now.duration_since(steady_since) < STEADY_FOR {
            return Err(NotYet::JustTraded);
        }
        if confirmed.is_empty() || self.differences(counted) != confirmed { Err(NotYet::Changed) } else { Ok(()) }
    }
}

/// Since when each difference is there. The broker lists a trade before the trade file or after it, so while the master
/// trades there are always differences that are none: only one that stays the same is shown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lasting {
    since: BTreeMap<(TradedContract, Product), (i64, Timestamp)>,
}

impl Lasting {
    /// Notes what differs now. It counts as the same difference while it has the same size, also when both counts move.
    pub fn note(&mut self, differences: &[MasterDifference], now: Timestamp) {
        let before = std::mem::take(&mut self.since);
        for one in differences {
            let (key, size) = ((one.contract.clone(), one.product), one.at_broker - one.counted);
            let since = before.get(&key).filter(|(before, _)| *before == size).map_or(now, |(_, since)| *since);
            self.since.insert(key, (size, since));
        }
    }

    /// Those that were there for [`STEADY_FOR`] at least.
    pub fn of(&self, differences: Vec<MasterDifference>, now: Timestamp) -> Vec<MasterDifference> {
        let lasts = |one: &MasterDifference| {
            let known = self.since.get(&(one.contract.clone(), one.product));
            known.is_some_and(|(size, since)| {
                *size == one.at_broker - one.counted && now.duration_since(*since) >= STEADY_FOR
            })
        };
        differences.into_iter().filter(lasts).collect()
    }
}

/// Trade files do not say how a trade is held. F&O is compared as one count of NRML and MIS together; of shares nobody
/// can tell what is delivery, and the broker takes that off its list after a day.
fn is_compared(contract: &TradedContract) -> bool {
    !contract.segment.is_cash()
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::master_file::Kind;
    use crate::mirroring::Segment;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_798_430_000 + second).unwrap()
    }

    fn row(symbol: &str, units: i64) -> NetPosition {
        let kind = Kind::Future { expiry: date(2026, 12, 29) };
        let contract = TradedContract { segment: Segment::NseFo, symbol: symbol.to_owned(), kind };
        NetPosition { contract, product: Product::Nrml, units }
    }

    fn differs(symbol: &str, counted: i64, at_broker: i64) -> MasterDifference {
        MasterDifference { contract: row(symbol, 0).contract, product: Product::Nrml, counted, at_broker }
    }

    fn reading(rows: &[NetPosition], second: i64, before: Option<&MasterReading>) -> MasterReading {
        MasterReading::new(rows.to_vec(), at(second), before).unwrap()
    }

    #[test]
    fn rule_20_only_contracts_that_differ_are_listed() {
        let read = reading(&[row("BANKNIFTY", 120), row("NIFTY", 650), row("SENSEX", -200)], 0, None);
        let counted = [row("BANKNIFTY", 120), row("SENSEX", -240), row("FINNIFTY", 60)];
        assert_eq!(
            read.differences(&counted),
            [differs("FINNIFTY", 60, 0), differs("NIFTY", 0, 650), differs("SENSEX", -240, -200)]
        );
    }

    #[test]
    fn rule_20_a_contract_that_the_broker_does_not_name_is_no_difference() {
        let sensex = row("SENSEX", 0).contract;
        let read = reading(&[row("NIFTY", 650)], 0, None).not_knowing([sensex].into());
        assert_eq!(read.differences(&[row("SENSEX", -240), row("NIFTY", 600)]), [differs("NIFTY", 600, 650)]);
    }

    fn share(product: Product, units: i64) -> NetPosition {
        let kind = Kind::Share { series: "EQ".to_owned() };
        let contract = TradedContract { segment: Segment::NseCash, symbol: "RELIANCE".to_owned(), kind };
        NetPosition { contract, product, units }
    }

    #[test]
    fn rule_20_shares_are_not_compared() {
        let read = reading(&[row("NIFTY", 65), share(Product::Cnc, 10), share(Product::Mis, 5)], 0, None);
        assert_eq!(read.differences(&[row("NIFTY", 65), share(Product::Cnc, 750)]), []);
    }

    #[test]
    fn rule_20_the_files_do_not_say_nrml_or_mis_so_both_count_together() {
        let intraday = NetPosition { product: Product::Mis, ..row("NIFTY", -65) };
        let read = reading(&[row("NIFTY", 650), intraday], 0, None);
        assert_eq!(read.differences(&[row("NIFTY", 585)]), []);
        assert_eq!(read.differences(&[row("NIFTY", 650)]), [differs("NIFTY", 650, 585)]);
    }

    #[test]
    fn rule_23_an_empty_answer_is_never_used() {
        assert_eq!(MasterReading::new([], at(0), None), None);
        assert_eq!(MasterReading::new([row("NIFTY", 0)], at(0), None), None);
        let only_shares = reading(&[share(Product::Cnc, 10)], 0, None);
        assert_eq!(only_shares.differences(&[row("NIFTY", 65)]), [differs("NIFTY", 65, 0)]);
    }

    #[test]
    fn rule_23_the_broker_is_believed_only_when_the_master_stood_still_for_15_seconds() {
        let rows = [row("NIFTY", 650)];
        let first = reading(&rows, 0, None);
        let (counted, seen) = ([], [differs("NIFTY", 0, 650)]);
        let take = |read: &MasterReading, last_trade, now| read.may_take_over(&seen, &counted, last_trade, at(now));
        assert_eq!(take(&first, None, 14), Err(NotYet::JustTraded));
        let again = reading(&rows, 12, Some(&first));
        assert_eq!(take(&again, None, 15), Ok(()));
        assert_eq!(take(&again, Some(at(2)), 16), Err(NotYet::JustTraded), "a trade came through the file");
        assert_eq!(take(&again, None, 43), Err(NotYet::NotRead), "the reading is too old");
        let moved = reading(&[row("NIFTY", 715)], 14, Some(&again));
        assert_eq!(take(&moved, None, 20), Err(NotYet::JustTraded));
        assert_eq!(take(&moved, None, 30), Err(NotYet::Changed), "the person confirmed 650");
    }

    #[test]
    fn rule_20_a_difference_is_shown_once_it_lasts() {
        let mut lasting = Lasting::default();
        let old = |counted, at_broker| vec![differs("NIFTY", counted, at_broker)];
        lasting.note(&old(0, 650), at(0));
        assert_eq!(lasting.of(old(0, 650), at(14)), []);
        // The master buys 65 more, and both counts have it: the older position is still what is missing.
        lasting.note(&old(65, 715), at(10));
        assert_eq!(lasting.of(old(65, 715), at(15)), old(65, 715));
        // The file has a trade that the broker does not list yet.
        assert_eq!(lasting.of(old(130, 715), at(16)), []);
        lasting.note(&old(130, 715), at(16));
        lasting.note(&old(130, 780), at(17));
        assert_eq!((lasting.of(old(130, 780), at(31)), lasting.of(old(130, 780), at(32))), (vec![], old(130, 780)));
        lasting.note(&[], at(33));
        lasting.note(&old(130, 780), at(34));
        assert_eq!(lasting.of(old(130, 780), at(40)), [], "it was gone in between");
    }
}
