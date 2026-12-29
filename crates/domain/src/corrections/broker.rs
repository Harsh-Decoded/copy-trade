//! The broker's list of positions of one account in the words of the comparison (rules 3, 5 and 25). What cannot be
//! read is kept as not known: it must never look like a position that is not there.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{SignedDuration, Timestamp};
use rust_decimal::Decimal;

use super::{FRESH_FOR, NetPosition};
use crate::accounts::Account;
use crate::broker::BrokerPositions;
use crate::contract_list::ContractList;
use crate::master_file::TradedContract;
use crate::mirroring::Product;

/// A list without any row can also come from a server that has just started. It counts once the broker has said the same
/// for this long, when the app counts something for the client.
pub const EMPTY_COUNTS_AFTER: SignedDuration = SignedDuration::from_secs(30);

/// What an account holds in one contract, held in one way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerHolding {
    /// As today's list writes it.
    pub contract: TradedContract,
    /// The client's product.
    pub product: Product,
    pub units: i64,
    pub average_price: Option<Decimal>,
    pub result_today: Option<Decimal>,
}

/// One answer of the broker about one client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrokerReading {
    /// When it was asked: a fill after this moment may not be in it.
    pub read_at: Timestamp,
    /// Also the rows of what was closed today.
    pub holdings: Vec<BrokerHolding>,
    /// Contracts with a row that could not be read. They are not known, which is not the same as nothing.
    pub unread: BTreeSet<TradedContract>,
    /// False when a row does not even say its contract, so that a contract without a row is not known either.
    pub is_complete: bool,
    /// Rows that have no place on the page: other segments, contracts outside today's list, and rows that could not be
    /// read.
    pub not_shown: usize,
    /// One of them is a position in a contract outside today's list. It has no name, so where the app counts such a
    /// contract the broker's number is not known.
    pub is_any_unlisted: bool,
    /// Since when the broker has listed nothing at all.
    pub empty_since: Option<Timestamp>,
    /// The whole account today, everything the app does not trade included (rule 25).
    pub result_today: Option<Decimal>,
}

/// Why an answer is not used at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotUsed {
    #[error("The broker answered with the positions of another account.")]
    AnotherAccount,
}

impl BrokerReading {
    /// `before` is the reading before this one, when nothing was filled for the account since.
    pub fn new(
        list: &BrokerPositions,
        account: &Account,
        contracts: &ContractList,
        read_at: Timestamp,
        before: Option<&Self>,
    ) -> Result<Self, NotUsed> {
        if !is_of(list, account) {
            return Err(NotUsed::AnotherAccount);
        }
        let mut held: BTreeMap<(&TradedContract, Product), BrokerHolding> = BTreeMap::new();
        let mut not_shown = list.unread.len() + usize::try_from(list.other_segments).unwrap_or(usize::MAX);
        let mut is_any_unlisted = false;
        for row in &list.positions {
            let Some(listed) = contracts.numbered(row.segment, row.number) else {
                not_shown += usize::from(row.units != 0);
                is_any_unlisted |= row.units != 0;
                continue;
            };
            let average_price = Some(row.average_price).filter(|price| !price.is_zero());
            held.entry((&listed.contract, row.product))
                .and_modify(|held| {
                    held.average_price = match (held.units, row.units) {
                        (_, 0) => held.average_price,
                        (0, _) => average_price,
                        // The broker's own way of joining two rows is not known.
                        _ => None,
                    };
                    held.units += row.units;
                    held.result_today = held.result_today.zip(row.result_today).map(|(one, other)| one + other);
                })
                .or_insert_with(|| BrokerHolding {
                    contract: listed.contract.clone(),
                    product: row.product,
                    units: row.units,
                    average_price,
                    result_today: row.result_today,
                });
        }
        let named = list.unread.iter().map(|row| row.segment.zip(row.number));
        let is_empty = list.positions.is_empty() && not_shown == 0;
        Ok(Self {
            read_at,
            holdings: held.into_values().collect(),
            is_complete: named.clone().all(|named| named.is_some()),
            unread: named
                .flatten()
                .filter_map(|(segment, number)| contracts.numbered(segment, number))
                .map(|listed| listed.contract.clone())
                .collect(),
            not_shown,
            is_any_unlisted,
            empty_since: is_empty.then(|| before.and_then(|before| before.empty_since).unwrap_or(read_at)),
            result_today: list.result_today,
        })
    }

    /// Rule 3.
    pub fn is_fresh(&self, now: Timestamp) -> bool {
        now.duration_since(self.read_at) <= FRESH_FOR
    }

    /// Whether the broker lists nothing, and has not said so for long ([`EMPTY_COUNTS_AFTER`]).
    pub fn is_newly_empty(&self) -> bool {
        self.empty_since.is_some_and(|since| self.read_at.duration_since(since) < EMPTY_COUNTS_AFTER)
    }

    pub fn holds_anything(&self) -> bool {
        self.not_shown > 0 || self.holdings.iter().any(|row| row.units != 0)
    }

    /// For comparing the master with the broker (rule 20). None when a row could not be read: the comparison would show
    /// a difference that is none.
    pub fn net_positions(&self) -> Option<Vec<NetPosition>> {
        let held = self.holdings.iter().map(|row| NetPosition {
            contract: row.contract.clone(),
            product: row.product,
            units: row.units,
        });
        (self.is_complete && self.unread.is_empty()).then(|| held.collect())
    }
}

/// Whether every row is of the account that was asked for. How the broker writes a dealer's own account is not known, so
/// there it only has to be one and the same.
fn is_of(list: &BrokerPositions, account: &Account) -> bool {
    let mut accounts = list.positions.iter().map(|row| row.account.as_str());
    match account {
        Account::Client(code) => accounts.all(|account| code.is(account)),
        Account::Pro => {
            let first = accounts.next();
            accounts.all(|account| Some(account) == first)
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::broker::{BrokerPosition, UnreadRow};
    use crate::contract_list::ListedContract;
    use crate::master_file::{AccountCode, Kind};
    use crate::mirroring::{Contract, Segment};

    const NRML: Product = Product::Nrml;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(1_798_435_800 + second).unwrap()
    }

    fn future(symbol: &str) -> TradedContract {
        let kind = Kind::Future { expiry: date(2026, 12, 29) };
        TradedContract { segment: Segment::NseFo, symbol: symbol.to_owned(), kind }
    }

    /// NIFTY is number 1, BANKNIFTY number 2.
    fn contracts() -> ContractList {
        ContractList::new([("NIFTY", 1), ("BANKNIFTY", 2)].map(|(symbol, number)| ListedContract {
            contract: future(symbol),
            number,
            name: format!("{symbol}26DECFUT"),
            sizes: Contract::new(30, Decimal::new(5, 2), None).unwrap(),
        }))
    }

    fn row(number: u64, product: Product, units: i64, average_price: Decimal) -> BrokerPosition {
        let result_today = Some(Decimal::from(units));
        let account = "tc0101".to_owned();
        BrokerPosition { account, segment: Segment::NseFo, number, product, units, average_price, result_today }
    }

    fn unread(segment: Option<Segment>, number: Option<u64>) -> UnreadRow {
        UnreadRow { trade_id: None, segment, number, why: "The broker's row has no Quantity".to_owned() }
    }

    fn read(list: &BrokerPositions, second: i64, before: Option<&BrokerReading>) -> BrokerReading {
        let account = Account::Client(AccountCode::parse("TC0101").unwrap());
        BrokerReading::new(list, &account, &contracts(), at(second), before).unwrap()
    }

    fn listed(positions: Vec<BrokerPosition>) -> BrokerPositions {
        BrokerPositions { positions, ..BrokerPositions::default() }
    }

    #[test]
    fn a_contract_is_found_by_its_number_and_two_rows_of_it_are_one_position() {
        let list = listed(vec![
            row(1, NRML, 130, Decimal::from(200)),
            row(1, NRML, -65, Decimal::from(210)),
            row(1, Product::Mis, 65, Decimal::from(205)),
            row(2, NRML, 0, Decimal::from(0)),
            row(2, NRML, 30, Decimal::from(480)),
        ]);
        let reading = read(&list, 0, None);
        let rows: Vec<_> = reading
            .holdings
            .iter()
            .map(|row| (row.contract.symbol.as_str(), row.product, row.units, row.average_price))
            .collect();
        assert_eq!(
            rows,
            [
                ("BANKNIFTY", NRML, 30, Some(Decimal::from(480))),
                ("NIFTY", NRML, 65, None),
                ("NIFTY", Product::Mis, 65, Some(Decimal::from(205))),
            ]
        );
        assert_eq!(reading.holdings[1].result_today, Some(Decimal::from(65)));
        assert_eq!((reading.is_complete, reading.not_shown, reading.empty_since), (true, 0, None));
    }

    #[test]
    fn a_row_that_cannot_be_read_makes_its_contract_unknown_and_not_empty() {
        let list = BrokerPositions {
            unread: vec![unread(Some(Segment::NseFo), Some(1))],
            other_segments: 2,
            ..listed(vec![
                row(2, NRML, 30, Decimal::from(480)),
                row(77, NRML, 30, Decimal::from(1)),
                row(78, NRML, 0, Decimal::from(0)),
            ])
        };
        let reading = read(&list, 0, None);
        assert_eq!(reading.unread, [future("NIFTY")].into());
        assert_eq!((reading.is_complete, reading.not_shown), (true, 4), "a closed one outside the list is no news");
        assert!(
            reading.is_any_unlisted && !read(&listed(vec![row(78, NRML, 0, Decimal::ZERO)]), 0, None).is_any_unlisted
        );
        assert_eq!(reading.net_positions(), None);
        let nameless = BrokerPositions { unread: vec![unread(None, Some(1))], ..BrokerPositions::default() };
        let reading = read(&nameless, 0, None);
        assert_eq!((reading.is_complete, reading.empty_since, reading.holds_anything()), (false, None, true));
    }

    #[test]
    fn the_positions_of_another_account_are_never_a_clients() {
        let other =
            |account: &str| BrokerPosition { account: account.to_owned(), ..row(1, NRML, 65, Decimal::from(200)) };
        let answer = |account: &Account, rows: Vec<BrokerPosition>| {
            BrokerReading::new(&listed(rows), account, &contracts(), at(0), None).map(|reading| reading.holdings.len())
        };
        let client = Account::Client(AccountCode::parse("TC0101").unwrap());
        assert_eq!(answer(&client, vec![other("TC0101"), other("TC0102")]), Err(NotUsed::AnotherAccount));
        assert_eq!(answer(&Account::Pro, vec![other("PRO1"), other("PRO1")]), Ok(1));
        assert_eq!(answer(&Account::Pro, vec![other("PRO1"), other("TC0102")]), Err(NotUsed::AnotherAccount));
    }

    #[test]
    fn rule_3_an_empty_list_counts_only_when_it_stays_empty() {
        let nothing = BrokerPositions::default();
        let first = read(&nothing, 0, None);
        let soon = read(&nothing, 29, Some(&first));
        let later = read(&nothing, 30, Some(&soon));
        assert!(first.is_newly_empty() && soon.is_newly_empty() && !later.is_newly_empty());
        let closed = read(&listed(vec![row(1, NRML, 0, Decimal::from(0))]), 31, Some(&later));
        assert_eq!((closed.empty_since, closed.is_newly_empty()), (None, false), "closed today is an answer");
        assert!(read(&nothing, 32, Some(&closed)).is_newly_empty(), "and then it starts anew");
    }
}
