//! Counting: each trade once although it stands in both files (rule 3), what the master holds (rules 8 and 10), and what
//! changed when a file was written again (rule 14).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use jiff::civil::{Date, DateTime};
use rust_decimal::Decimal;

use super::{FileKind, FileTrade, TradedContract};
use crate::mirroring::{MasterPosition, Product, Side};

/// The exchange's number tells a trade apart within its contract and side.
fn by_number(trade: &FileTrade) -> Option<(&TradedContract, Side, &str)> {
    trade.number.as_deref().map(|number| (&trade.contract, trade.side, number))
}

fn by_details(trade: &FileTrade) -> (&TradedContract, Side, i64, Decimal, DateTime) {
    (&trade.contract, trade.side, trade.units, trade.price, trade.at)
}

/// For each of `these` the place of the same trade among `those`. Two trades are the same when the exchange gave them
/// the same number; where one has no number, when contract, side, quantity, price, time and order agree. Each of
/// `those` is used once, so two equal fills stay two.
fn pair(these: &[&FileTrade], those: &[&FileTrade]) -> Vec<Option<usize>> {
    let mut used = vec![false; those.len()];
    let mut numbers = HashMap::new();
    let mut details: HashMap<_, Vec<usize>> = HashMap::new();
    for (at, trade) in those.iter().enumerate() {
        if let Some(key) = by_number(trade) {
            numbers.insert(key, at);
        }
        details.entry(by_details(trade)).or_default().push(at);
    }
    let mut pairs: Vec<Option<usize>> = these
        .iter()
        .map(|trade| {
            let at = *numbers.get(&by_number(trade)?)?;
            used[at] = true;
            Some(at)
        })
        .collect();
    for (trade, found) in these.iter().zip(&mut pairs).filter(|(_, found)| found.is_none()) {
        let same = |other: &FileTrade| {
            let one_has_no_number = trade.number.is_none() || other.number.is_none();
            let same_order = trade.order.is_none() || other.order.is_none() || trade.order == other.order;
            one_has_no_number && same_order
        };
        let candidates = details.get(&by_details(trade)).into_iter().flatten().copied();
        *found = candidates.into_iter().find(|&at| !used[at] && same(those[at]));
        if let Some(at) = *found {
            used[at] = true;
        }
    }
    pairs
}

/// For each of `these` the place of the same trade in the other kind of file, when it stands there too (rule 3). Both
/// hold the trades of one segment and one day.
pub fn also_in(these: &[&FileTrade], other_file: &[&FileTrade]) -> Vec<Option<usize>> {
    pair(these, other_file)
}

/// Who said that the master holds something that no counted trade shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AdjustedBy {
    /// The broker's list of a master that is an XTS account: positions of the days before the app counted.
    Account,
    /// A person who took over a difference by hand.
    Person,
}

/// A change of the master's position without a trade. It is no step for the clients, and it stays when a file is counted
/// again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adjustment {
    pub contract: TradedContract,
    pub product: Product,
    /// What is added to the position: above zero bought, below zero sold. Not the new position.
    pub units: i64,
    pub day: Date,
    pub by: AdjustedBy,
}

/// What the master holds in one contract and one way of holding it, and how it came there today.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub contract: TradedContract,
    pub product: Product,
    /// The files its trades stand in. Empty for a master that is an XTS account.
    pub from: BTreeSet<FileKind>,
    /// Trades of the days before today, and every adjustment.
    pub earlier_days: i64,
    pub bought_today: i64,
    pub sold_today: i64,
    /// None when only an adjustment tells of it.
    pub last_trade: Option<DateTime>,
}

impl Held {
    fn nothing(contract: &TradedContract, product: Product) -> Self {
        Self {
            contract: contract.clone(),
            product,
            from: BTreeSet::new(),
            earlier_days: 0,
            bought_today: 0,
            sold_today: 0,
            last_trade: None,
        }
    }

    pub fn now(&self) -> i64 {
        self.earlier_days + self.bought_today - self.sold_today
    }
}

/// Whether something of `day` can still be held today: the broker closes intraday positions in the evening.
pub fn is_still_held(product: Product, day: Date, today: Date) -> bool {
    product != Product::Mis || day >= today
}

/// Position = from earlier days + bought - sold (rule 8), for each contract and way of holding. `trades` are the ones
/// that count, each once with the files it stands in; `last_session` is today, or the last trading day when today is
/// none: a contract that expired before it is gone (rule 10). A contract that was closed on an earlier day is not listed.
pub fn positions<'t>(
    trades: impl IntoIterator<Item = (&'t [FileKind], &'t FileTrade)>,
    adjustments: impl IntoIterator<Item = &'t Adjustment>,
    today: Date,
    last_session: Date,
) -> Vec<Held> {
    let is_gone = |contract: &TradedContract| contract.expiry().is_some_and(|expiry| expiry < last_session);
    let mut held: BTreeMap<(&TradedContract, Product), Held> = BTreeMap::new();
    let mut shares: BTreeMap<&TradedContract, Vec<(DateTime, i64)>> = BTreeMap::new();
    for (files, trade) in trades {
        if is_gone(&trade.contract) || !is_still_held(trade.product, trade.at.date(), today) {
            continue;
        }
        let row = held
            .entry((&trade.contract, trade.product))
            .or_insert_with(|| Held::nothing(&trade.contract, trade.product));
        row.from.extend(files);
        row.last_trade = row.last_trade.max(Some(trade.at));
        match trade.side {
            side if trade.at.date() < today && trade.product == Product::Cnc => {
                shares.entry(&trade.contract).or_default().push((trade.at, side.signed(trade.units)));
            }
            side if trade.at.date() < today => row.earlier_days += side.signed(trade.units),
            Side::Buy => row.bought_today += trade.units,
            Side::Sell => row.sold_today += trade.units,
        }
    }
    for Adjustment { contract, product, units, day, .. } in adjustments {
        if is_gone(contract) || !is_still_held(*product, *day, today) {
            continue;
        }
        let row = held.entry((contract, *product)).or_insert_with(|| Held::nothing(contract, *product));
        match product {
            // Before the trades of its day.
            Product::Cnc => shares.entry(contract).or_default().push((day.at(0, 0, 0, 0), *units)),
            _ => row.earlier_days += units,
        }
    }
    // Shares are counted one change after the other, as mirroring counts them: more sold than counted leaves zero.
    for (contract, mut changes) in shares {
        changes.sort_by_key(|(at, _)| *at);
        let mut position = MasterPosition::default();
        changes.into_iter().for_each(|(_, units)| position.adjust(units, Product::Cnc));
        if let Some(row) = held.get_mut(&(contract, Product::Cnc)) {
            row.earlier_days = position.net();
        }
    }
    let is_traded_today = |row: &Held| row.last_trade.is_some_and(|at| at.date() >= today);
    held.into_values().filter(|row| row.earlier_days != 0 || is_traded_today(row)).collect()
}

/// One contract whose position is not the same in the new file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub contract: TradedContract,
    pub before: i64,
    pub now: i64,
}

/// A file that was written again, against what was counted from it before (rule 14).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recount {
    /// Contracts whose position is not the same. Empty: reading goes on by itself.
    pub differences: Vec<Difference>,
    /// As much bought and as much sold in every contract as before: nothing is missing. With the same positions but not
    /// this, the file may be half written: a contract that was bought and sold again is zero without its trades too.
    pub is_complete: bool,
    /// How many contracts were compared.
    pub contracts: usize,
    /// Places in the new file of the trades that came after the last one counted before.
    pub newer: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Total {
    bought: i64,
    sold: i64,
}

impl Total {
    fn add(&mut self, trade: &FileTrade) {
        match trade.side {
            Side::Buy => self.bought += trade.units,
            Side::Sell => self.sold += trade.units,
        }
    }

    fn net(self) -> i64 {
        self.bought - self.sold
    }
}

/// Compares what was counted before with what the new file holds. Trades of the new file that were not counted before
/// and are as new as the last counted one are simply newer: they are no difference.
pub fn recount(before: &[&FileTrade], new_file: &[&FileTrade]) -> Recount {
    let mut known = vec![false; new_file.len()];
    for at in pair(before, new_file).into_iter().flatten() {
        known[at] = true;
    }
    let last = before.iter().map(|trade| trade.at).max();
    let newer: Vec<usize> =
        (0..new_file.len()).filter(|&at| !known[at] && last.is_none_or(|last| new_file[at].at >= last)).collect();
    let is_newer: BTreeSet<usize> = newer.iter().copied().collect();
    let mut totals: BTreeMap<&TradedContract, (Total, Total)> = BTreeMap::new();
    for trade in before {
        totals.entry(&trade.contract).or_default().0.add(trade);
    }
    for (_, trade) in new_file.iter().enumerate().filter(|(at, _)| !is_newer.contains(at)) {
        totals.entry(&trade.contract).or_default().1.add(trade);
    }
    let contracts = totals.len();
    let is_complete = totals.values().all(|(before, now)| before == now);
    let differences = totals
        .into_iter()
        .map(|(contract, (before, now))| Difference {
            contract: contract.clone(),
            before: before.net(),
            now: now.net(),
        })
        .filter(|difference| difference.before != difference.now)
        .collect();
    Recount { differences, is_complete, contracts, newer }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::master_file::{Kind, OptionType};
    use crate::mirroring::Segment;

    const MONDAY: Date = date(2026, 12, 28);

    fn future(symbol: &str, expiry: Date) -> TradedContract {
        TradedContract { segment: Segment::NseFo, symbol: symbol.to_owned(), kind: Kind::Future { expiry } }
    }

    fn nifty() -> TradedContract {
        future("NIFTY", date(2026, 12, 29))
    }

    fn trade(number: &str, side: Side, units: i64, day: Date, second: i8) -> FileTrade {
        FileTrade {
            number: (!number.is_empty()).then(|| number.to_owned()),
            order: Some("5100087".to_owned()),
            contract: nifty(),
            product: Product::Nrml,
            side,
            units,
            price: Decimal::new(2_594_820, 2),
            at: day.at(10, 47, second, 0),
        }
    }

    fn refs(trades: &[FileTrade]) -> Vec<&FileTrade> {
        trades.iter().collect()
    }

    fn in_xts(trades: &[FileTrade]) -> impl Iterator<Item = (&[FileKind], &FileTrade)> {
        trades.iter().map(|trade| (&[FileKind::Xts][..], trade))
    }

    #[test]
    fn rule_3_a_trade_that_stands_in_both_files_counts_once() {
        let xts = [trade("1", Side::Buy, 65, MONDAY, 1), trade("2", Side::Buy, 65, MONDAY, 2)];
        let gets = [trade("2", Side::Buy, 65, MONDAY, 2), trade("3", Side::Buy, 65, MONDAY, 2)];
        assert_eq!(also_in(&refs(&gets), &refs(&xts)), [Some(1), None]);
        // The exchange can use a number again in another contract, and for the other side of the same trade.
        let mut other = [trade("2", Side::Buy, 65, MONDAY, 2), trade("2", Side::Sell, 65, MONDAY, 2)];
        other[0].contract = future("BANKNIFTY", date(2026, 12, 29));
        assert_eq!(also_in(&refs(&other), &refs(&xts)), [None, None]);
    }

    #[test]
    fn rule_3_without_a_trade_number_the_details_decide_and_equal_fills_stay_apart() {
        let xts = [trade("1", Side::Buy, 65, MONDAY, 1), trade("2", Side::Buy, 65, MONDAY, 1)];
        let gets = [
            trade("", Side::Buy, 65, MONDAY, 1),
            trade("", Side::Buy, 65, MONDAY, 1),
            trade("", Side::Buy, 65, MONDAY, 1),
        ];
        assert_eq!(also_in(&refs(&gets), &refs(&xts)), [Some(0), Some(1), None], "two are the same, the third is more");
        let mut of_another_order = [trade("", Side::Buy, 65, MONDAY, 1)];
        of_another_order[0].order = Some("9".to_owned());
        assert_eq!(also_in(&refs(&of_another_order), &refs(&xts)), [None]);
    }

    #[test]
    fn rule_8_a_position_is_earlier_days_plus_bought_minus_sold() {
        let friday = date(2026, 12, 24);
        let trades = [
            trade("1", Side::Buy, 195, friday, 0),
            trade("1", Side::Buy, 65, MONDAY, 1),
            trade("2", Side::Sell, 130, MONDAY, 2),
        ];
        let files: [&[FileKind]; 3] = [&[FileKind::Gets], &[FileKind::Gets], &[FileKind::Xts]];
        let held = positions(files.into_iter().zip(&trades), [], MONDAY, MONDAY);
        assert_eq!(held.len(), 1);
        assert_eq!((held[0].earlier_days, held[0].bought_today, held[0].sold_today), (195, 65, 130));
        assert_eq!(held[0].now(), 130);
        assert_eq!(held[0].from, BTreeSet::from(FileKind::ALL));
        assert_eq!(held[0].last_trade, Some(trades[2].at));
    }

    #[test]
    fn a_contract_closed_on_an_earlier_day_is_not_listed_and_one_closed_today_is() {
        let friday = date(2026, 12, 24);
        let closed = [trade("1", Side::Buy, 65, friday, 0), trade("2", Side::Sell, 65, friday, 1)];
        let list = |trades: &[FileTrade]| positions(in_xts(trades), [], MONDAY, MONDAY).len();
        assert_eq!(list(&closed), 0);
        assert_eq!(list(&[trade("1", Side::Buy, 65, MONDAY, 0), trade("2", Side::Sell, 65, MONDAY, 1)]), 1);
    }

    #[test]
    fn rule_10_an_expired_contract_leaves_on_the_next_trading_day() {
        let (expiry, day_after) = (date(2026, 12, 29), date(2026, 12, 30));
        let trades = [trade("1", Side::Buy, 65, MONDAY, 0)];
        let list = |today, session| positions(in_xts(&trades), [], today, session).len();
        assert_eq!(list(expiry, expiry), 1);
        assert_eq!(list(day_after, day_after), 0);
        assert_eq!(list(day_after, expiry), 1, "the day after is a holiday: still listed");
    }

    #[test]
    fn rule_14_the_same_trades_in_another_layout_are_the_same() {
        let before = [trade("1", Side::Buy, 65, MONDAY, 1), trade("2", Side::Buy, 65, MONDAY, 2)];
        let after = [
            trade("", Side::Buy, 65, MONDAY, 1),
            trade("", Side::Buy, 65, MONDAY, 2),
            trade("", Side::Buy, 65, MONDAY, 2),
            trade("", Side::Sell, 130, MONDAY, 9),
        ];
        let recount = recount(&refs(&before), &refs(&after));
        assert_eq!(recount, Recount { differences: vec![], is_complete: true, contracts: 1, newer: vec![2, 3] });
    }

    #[test]
    fn rule_14_a_trade_left_out_or_slipped_in_is_a_difference() {
        let before = [
            trade("1", Side::Buy, 65, MONDAY, 1),
            trade("2", Side::Buy, 65, MONDAY, 2),
            trade("3", Side::Buy, 65, MONDAY, 3),
        ];
        let left_out = recount(&refs(&before), &[&before[0], &before[2]]);
        assert_eq!(left_out.differences, [Difference { contract: nifty(), before: 195, now: 130 }]);
        let slipped_in = trade("9", Side::Sell, 65, MONDAY, 0);
        let recounted = recount(&refs(&before), &[&slipped_in, &before[0], &before[1], &before[2]]);
        assert_eq!(recounted.differences, [Difference { contract: nifty(), before: 195, now: 130 }]);
        assert!(recounted.newer.is_empty());
        let empty = recount(&refs(&before), &[]);
        assert_eq!(empty.differences, [Difference { contract: nifty(), before: 195, now: 0 }]);
    }

    #[test]
    fn rule_14_a_half_written_file_is_not_complete_although_the_position_is_the_same() {
        let before = [trade("1", Side::Buy, 65, MONDAY, 1), trade("2", Side::Sell, 65, MONDAY, 2)];
        let half = recount(&refs(&before), &[]);
        assert!(half.differences.is_empty() && !half.is_complete);
        assert!(recount(&refs(&before), &refs(&before)).is_complete);
        assert!(recount(&[], &refs(&before)).is_complete, "nothing was counted yet, so nothing can be missing");
    }

    #[test]
    fn contracts_that_differ_only_in_strike_are_counted_apart() {
        let option = |strike: i64| {
            let kind = Kind::Option { expiry: date(2026, 12, 29), strike: strike.into(), option_type: OptionType::Put };
            let mut trade = trade("1", Side::Buy, 65, MONDAY, 0);
            trade.contract.kind = kind;
            trade
        };
        let trades = [option(25900), option(26000)];
        assert_eq!(positions(in_xts(&trades), [], MONDAY, MONDAY).len(), 2);
    }

    #[test]
    fn part_8_rule_10_each_way_of_holding_a_contract_is_a_position_of_its_own() {
        let mut trades = [trade("1", Side::Buy, 130, MONDAY, 0), trade("2", Side::Sell, 65, MONDAY, 1)];
        trades[1].product = Product::Mis;
        let held = positions(in_xts(&trades), [], MONDAY, MONDAY);
        let now: Vec<_> = held.iter().map(|row| (row.product, row.now())).collect();
        assert_eq!(now, [(Product::Nrml, 130), (Product::Mis, -65)]);
    }

    #[test]
    fn part_8_rule_10_an_intraday_position_of_an_earlier_day_is_gone() {
        let friday = date(2026, 12, 24);
        let mut trades = [trade("1", Side::Buy, 65, friday, 0), trade("2", Side::Sell, 65, MONDAY, 1)];
        trades.iter_mut().for_each(|trade| trade.product = Product::Mis);
        let of =
            |day| Adjustment { contract: nifty(), product: Product::Mis, units: 130, day, by: AdjustedBy::Account };
        let held = positions(in_xts(&trades), &[of(friday)], MONDAY, MONDAY);
        assert_eq!((held.len(), held[0].earlier_days, held[0].now()), (1, 0, -65));
        assert!(positions(in_xts(&trades[..1]), &[of(friday)], MONDAY, MONDAY).is_empty());
        let named_today = positions([], &[of(MONDAY)], MONDAY, MONDAY);
        assert_eq!(named_today[0].now(), 130, "the broker lists it this morning although it is intraday");
    }

    #[test]
    fn part_8_rule_14_shares_sold_beyond_the_count_leave_zero_as_in_mirroring() {
        let (friday, share) = (date(2026, 12, 24), Kind::Share { series: "EQ".to_owned() });
        let share = TradedContract { segment: Segment::NseCash, symbol: "RELIANCE".to_owned(), kind: share };
        let trade = |number: &str, side, units, day| {
            let trade = trade(number, side, units, day, 0);
            FileTrade { contract: share.clone(), product: Product::Cnc, ..trade }
        };
        let earlier = |trades: &[FileTrade], adjustments: &[Adjustment]| {
            positions(in_xts(trades), adjustments, MONDAY, MONDAY).first().map_or(0, |row| row.earlier_days)
        };
        let (wednesday, thursday) = (date(2026, 12, 23), friday);
        let trades = [trade("1", Side::Sell, 100, wednesday), trade("2", Side::Buy, 150, thursday)];
        assert_eq!(earlier(&trades, &[]), 150, "the 100 came from shares of before");
        let from_zero = |units, day| Adjustment {
            contract: share.clone(),
            product: Product::Cnc,
            units,
            day,
            by: AdjustedBy::Account,
        };
        assert_eq!(earlier(&trades, &[from_zero(-150, MONDAY)]), 0);
        // Counted from zero on Thursday morning, before the purchase of that day.
        let held_before = [trade("1", Side::Buy, 250, wednesday), trade("2", Side::Buy, 150, thursday)];
        assert_eq!(earlier(&held_before, &[from_zero(-250, thursday)]), 150);
    }

    #[test]
    fn part_8_rule_12_an_adjustment_counts_with_the_earlier_days_until_the_contract_is_gone() {
        let of = |product, units, by| Adjustment { contract: nifty(), product, units, day: MONDAY, by };
        let adjustments = [
            of(Product::Nrml, -650, AdjustedBy::Account),
            of(Product::Nrml, 65, AdjustedBy::Person),
            of(Product::Mis, 65, AdjustedBy::Person),
        ];
        let trades = [trade("1", Side::Buy, 130, MONDAY, 0)];
        let held = positions(in_xts(&trades), &adjustments, MONDAY, MONDAY);
        assert_eq!((held[0].earlier_days, held[0].bought_today, held[0].now()), (-585, 130, -455));
        assert_eq!((held[1].product, held[1].now(), held[1].last_trade), (Product::Mis, 65, None));
        assert!(held[1].from.is_empty(), "no file tells of it");
        let (expiry, day_after) = (date(2026, 12, 29), date(2026, 12, 30));
        assert_eq!(positions([], &adjustments, expiry, expiry).len(), 1, "the intraday one is gone");
        assert_eq!(positions([], &adjustments, day_after, day_after).len(), 0);
    }
}
