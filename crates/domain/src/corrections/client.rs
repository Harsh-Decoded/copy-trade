//! One client beside its master, contract by contract (rules 1 to 8): what the app counts, what the broker says and what
//! the client should have come together here.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use rust_decimal::Decimal;

use super::{BrokerHolding, BrokerReading, Compared, NetPosition, Standing};
use crate::contract_list::ContractList;
use crate::ist::ist_day;
use crate::master_file::TradedContract;
use crate::mirroring::{ClientPosition, ClientSettings, Ledger, Product};

/// Why a client waits until the master is out of a contract (rule 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaitsFor {
    MissedEntry,
    /// The master's file was counted again.
    Recounted,
    ClosedByHand,
    ClosedAtLimit,
    /// The master was in the contract before the client came.
    JoinedLater,
}

/// What the app counts for one client in one contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPosition {
    pub contract: TradedContract,
    /// The master's product; the client may trade another one ([`ClientSettings::product_for`]).
    pub product: Product,
    /// The client's product while something is held or on its way in it, whatever the settings say meanwhile.
    pub traded_as: Option<Product>,
    pub position: ClientPosition,
    /// What its filled orders come to.
    pub ledger: Ledger,
    /// See [`Compared::left_open`]. The ledger has it.
    pub left_open: i64,
    pub waits_for: Option<WaitsFor>,
}

/// The orders of the app for one client in one contract and the client's own product.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OrderState {
    pub is_on_its_way: bool,
    pub last_fill_at: Option<Timestamp>,
}

/// Where a client's positions are read.
#[derive(Debug, Clone, Copy)]
pub enum ReadFrom<'a> {
    /// TEST: nothing exists but the app's own count (rule 1).
    AppOnly,
    /// LIVE; None before the first answer.
    Broker(Option<&'a BrokerReading>),
}

/// Everything known about one client at one moment.
#[derive(Debug, Clone, Copy)]
pub struct ClientNow<'a> {
    pub settings: &'a ClientSettings,
    pub app: &'a [AppPosition],
    /// By contract, as today's list writes it, and the client's product.
    pub orders: &'a BTreeMap<(TradedContract, Product), OrderState>,
    pub read: ReadFrom<'a>,
}

/// What is the same for all clients at that moment.
#[derive(Debug, Clone, Copy)]
pub struct Market<'a> {
    pub list: &'a ContractList,
    /// The last prices that are live, by contract as today's list writes it.
    pub prices: &'a BTreeMap<TradedContract, Decimal>,
    pub now: Timestamp,
}

impl Market<'_> {
    /// The contract as today's list writes it. A share can come without its series, or with one that BSE has changed since.
    pub fn as_listed<'c>(&'c self, contract: &'c TradedContract) -> &'c TradedContract {
        self.list.find(contract).map_or(contract, |listed| &listed.contract)
    }

    pub fn last_price(&self, contract: &TradedContract) -> Option<Decimal> {
        self.prices.get(self.as_listed(contract)).copied()
    }
}

/// Names one row of a client. What the client opened alone stands apart, also in a contract and product that the master
/// holds and the client trades as another product.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowKey {
    pub is_own: bool,
    /// As today's list writes it.
    pub contract: TradedContract,
    /// The master's product, or the client's for a position of its own.
    pub product: Product,
}

/// One contract of one client, as a person sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientRow {
    pub key: RowKey,
    /// As the app counts it, for an order and the count.
    pub contract: TradedContract,
    /// The product of the client's orders.
    pub traded_as: Product,
    pub compared: Compared,
    /// What the client had at the last reading, also when that is too old to count.
    pub last_known: Option<i64>,
    pub average_price: Option<Decimal>,
    pub last_price: Option<Decimal>,
    pub result_today: Option<Decimal>,
    pub waits_for: WaitsFor,
}

impl ClientRow {
    pub fn standing(&self) -> Standing {
        self.compared.standing()
    }

    /// Rule 5 where the app knows the contract and counts nothing in it: it is not mirrored to this client, or a person
    /// closed it here while the master was out. After an exit of the master rule 6 holds for the rest of the day.
    fn is_opened_alone(&self) -> bool {
        let Compared { master, should, app, has, is_order_on_its_way, .. } = self.compared;
        let is_held = self.traded_as != Product::Cnc && has.is_some_and(|units| units != 0);
        let was_closed_here = master == 0 && app.is_some_and(|app| app.is_waiting);
        is_held && !is_order_on_its_way && self.compared.counted() == 0 && (should.is_none() || was_closed_here)
    }
}

impl AppPosition {
    /// What the app opened and does not know to be closed.
    fn held(&self) -> i64 {
        self.position.held + self.left_open
    }

    fn client_product(&self, settings: &ClientSettings) -> Product {
        self.traded_as.unwrap_or_else(|| settings.product_for(self.product))
    }

    /// Whether the contract is still the app's business: held, wanted or waited for, or traded by the app today.
    fn counts(&self, order: OrderState, now: Timestamp) -> bool {
        let ClientPosition { held, target, is_waiting } = self.position;
        let is_filled_today = order.last_fill_at.is_some_and(|at| ist_day(at) == ist_day(now));
        held != 0 || target != 0 || self.left_open != 0 || is_waiting || order.is_on_its_way || is_filled_today
    }

    /// Rule 8 in TEST.
    fn result_today(&self, last_price: Option<Decimal>) -> Option<Decimal> {
        let open = if self.ledger.units == 0 { Decimal::ZERO } else { self.ledger.open(last_price?) };
        Some(self.ledger.closed_today + open)
    }
}

/// A contract of the master, or one that the app opened for the client.
struct Mirrored<'a> {
    /// As today's list writes it.
    contract: &'a TradedContract,
    counted_as: &'a TradedContract,
    product: Product,
    /// The client's product.
    traded_as: Product,
    is_listed: bool,
    master: i64,
    should: Option<i64>,
    app: Option<&'a AppPosition>,
}

impl Mirrored<'_> {
    /// What the client has from the app, when nobody else knows it (rules 1 and 4).
    fn held(&self) -> i64 {
        self.app.map_or(0, AppPosition::held)
    }
}

/// What the broker says about one contract in the client's product.
struct AtBroker<'a> {
    row: Option<&'a BrokerHolding>,
    units: Option<i64>,
    is_fresh: bool,
    is_before_a_fill: bool,
}

impl ClientNow<'_> {
    /// Every position of the client beside `master`, its master's positions: what the app mirrors first, then what the
    /// client opened alone. A contract that is not mirrored to this client and that it does not hold has no row.
    pub fn rows(&self, master: &[NetPosition], market: &Market<'_>) -> Vec<ClientRow> {
        // The broker knows only the client's product. Where the client trades several products of the master as one, their
        // rows share the broker's number.
        let mut groups: BTreeMap<(&TradedContract, Product), Vec<Mirrored<'_>>> = BTreeMap::new();
        for one in self.mirrored(master, market) {
            groups.entry((one.contract, one.traded_as)).or_default().push(one);
        }
        let mut rows = Vec::new();
        let mut of_app = BTreeSet::new();
        for ((contract, product), group) in &groups {
            let group = self.group_rows(contract, *product, group, market);
            if !group.iter().any(ClientRow::is_opened_alone) {
                of_app.insert((*contract, *product));
                rows.extend(group);
            }
        }
        rows.extend(self.own_rows(|contract, product| of_app.contains(&(contract, product)), market));
        rows.sort_by(|a, b| a.key.cmp(&b.key));
        rows
    }

    /// Rules 8 and 25. None while a part of it is not known.
    pub fn result_today(&self, market: &Market<'_>) -> Option<Decimal> {
        match self.read {
            ReadFrom::AppOnly => {
                self.app.iter().map(|app| app.result_today(market.last_price(&app.contract))).sum::<Option<Decimal>>()
            }
            ReadFrom::Broker(reading) => {
                let reading = reading.filter(|reading| reading.is_fresh(market.now))?;
                if self.is_doubted(reading) { None } else { reading.result_today }
            }
        }
    }

    /// Whether the client holds anything, its own positions included. True also when only the last reading says so.
    pub fn has_positions(&self) -> bool {
        let at_broker = match self.read {
            ReadFrom::AppOnly | ReadFrom::Broker(None) => false,
            ReadFrom::Broker(Some(reading)) => reading.holds_anything(),
        };
        at_broker || self.app.iter().any(|app| app.position.held != 0 || app.left_open != 0)
    }

    /// An empty list while the app counts something that must stand in it, also what was left open. Delivery shares
    /// leave the list after a day.
    pub fn is_doubted(&self, reading: &BrokerReading) -> bool {
        let is_expected = |app: &AppPosition| app.held() != 0 && app.client_product(self.settings) != Product::Cnc;
        reading.is_newly_empty() && self.app.iter().any(is_expected)
    }

    fn mirrored<'s>(&'s self, master: &'s [NetPosition], market: &'s Market<'_>) -> Vec<Mirrored<'s>> {
        let mut all: BTreeMap<(&TradedContract, Product), Mirrored<'_>> = BTreeMap::new();
        for row in master.iter().filter(|row| row.units != 0) {
            let contract = market.as_listed(&row.contract);
            let nothing = Mirrored {
                contract,
                counted_as: &row.contract,
                product: row.product,
                traded_as: self.settings.product_for(row.product),
                is_listed: false,
                master: 0,
                should: None,
                app: None,
            };
            all.entry((contract, row.product)).or_insert(nothing).master += row.units;
        }
        for app in self.app {
            let contract = market.as_listed(&app.contract);
            let traded_as = app.client_product(self.settings);
            let order = self.order(contract, traded_as);
            let key = (contract, app.product);
            if app.counts(order, market.now) || all.contains_key(&key) {
                let nothing = Mirrored {
                    contract,
                    counted_as: &app.contract,
                    product: app.product,
                    traded_as,
                    is_listed: false,
                    master: 0,
                    should: None,
                    app: None,
                };
                let one = all.entry(key).or_insert(nothing);
                (one.app, one.counted_as, one.traded_as) = (Some(app), &app.contract, traded_as);
            }
        }
        let with_should = all.into_values().map(|one| {
            let listed = market.list.find(one.contract).map(|listed| &listed.sizes);
            let target = one.app.map_or(0, |app| app.position.target);
            let should = self.settings.should_hold(one.contract.segment, one.product, one.master, target, listed);
            Mirrored { should, is_listed: listed.is_some(), ..one }
        });
        with_should.filter(|one| one.should.is_some() || one.app.is_some()).collect()
    }

    fn group_rows(
        &self,
        contract: &TradedContract,
        product: Product,
        group: &[Mirrored<'_>],
        market: &Market<'_>,
    ) -> Vec<ClientRow> {
        let order = self.order(contract, product);
        let at_broker = self.at_broker(contract, product, order, market);
        let last_price = market.last_price(contract);
        let held: i64 = group.iter().map(Mirrored::held).sum();
        // What the broker has more or less than the app counts can only belong to one row; the sum stays right.
        let main = (0..group.len()).rev().max_by_key(|at| group[*at].held().abs()).unwrap_or(0);
        let row = |(at, one): (usize, &Mirrored<'_>)| {
            let is_main = at == main;
            let units_here = |units: i64| one.held() + if is_main { units - held } else { 0 };
            let (last_known, is_fresh) = match &at_broker {
                None => (Some(one.held()), true),
                Some(broker) => (broker.units.map(units_here), broker.is_fresh),
            };
            let own_result = || one.app.map_or(Some(Decimal::ZERO), |app| app.result_today(last_price));
            let result_today = match (&self.read, at_broker.as_ref()) {
                (ReadFrom::AppOnly, _) => own_result(),
                _ if !is_main => Some(Decimal::ZERO),
                (ReadFrom::Broker(_), Some(broker)) => broker.result_today(),
                // Rule 4: once the broker no longer lists the shares, it counts no result of today for them either.
                (ReadFrom::Broker(reading), None) => {
                    reading.filter(|reading| reading.is_fresh(market.now)).and_then(|r| result_of(r, contract, product))
                }
            };
            ClientRow {
                key: RowKey { is_own: false, contract: contract.clone(), product: one.product },
                contract: one.counted_as.clone(),
                traded_as: product,
                compared: Compared {
                    is_listed: one.is_listed,
                    master: one.master,
                    should: one.should,
                    app: one.app.map(|app| app.position),
                    left_open: one.app.map_or(0, |app| app.left_open),
                    has: last_known.filter(|_| is_fresh),
                    is_order_on_its_way: order.is_on_its_way
                        || at_broker.as_ref().is_some_and(|broker| broker.is_before_a_fill),
                },
                last_known,
                average_price: match &at_broker {
                    Some(broker) => broker.row.and_then(|row| row.average_price),
                    None => one.app.filter(|app| app.ledger.units != 0).map(|app| app.ledger.average),
                },
                last_price,
                result_today,
                waits_for: one.app.and_then(|app| app.waits_for).unwrap_or(match one.app {
                    Some(_) => WaitsFor::MissedEntry,
                    None => WaitsFor::JoinedLater,
                }),
            }
        };
        group.iter().enumerate().map(row).collect()
    }

    /// Rule 5.
    fn own_rows(&self, is_mirrored: impl Fn(&TradedContract, Product) -> bool, market: &Market<'_>) -> Vec<ClientRow> {
        let ReadFrom::Broker(Some(reading)) = self.read else { return Vec::new() };
        let own = reading.holdings.iter().filter(|row| row.units != 0 && !is_mirrored(&row.contract, row.product));
        own.map(|row| {
            let order = self.order(&row.contract, row.product);
            let is_fresh = reading.is_fresh(market.now);
            ClientRow {
                key: RowKey { is_own: true, contract: row.contract.clone(), product: row.product },
                contract: row.contract.clone(),
                traded_as: row.product,
                compared: Compared {
                    is_listed: true,
                    master: 0,
                    should: None,
                    app: None,
                    left_open: 0,
                    has: is_fresh.then_some(row.units),
                    is_order_on_its_way: order.is_on_its_way || is_before(reading, order),
                },
                last_known: Some(row.units),
                average_price: row.average_price,
                last_price: market.last_price(&row.contract),
                result_today: row.result_today.filter(|_| is_fresh),
                waits_for: WaitsFor::JoinedLater,
            }
        })
        .collect()
    }

    /// None when the app's own count is what the client has: in TEST, and for delivery shares (rule 4).
    fn at_broker(
        &self,
        contract: &TradedContract,
        product: Product,
        order: OrderState,
        market: &Market<'_>,
    ) -> Option<AtBroker<'_>> {
        let reading = match self.read {
            ReadFrom::Broker(reading) if product != Product::Cnc => reading,
            _ => return None,
        };
        let Some(reading) = reading else {
            return Some(AtBroker { row: None, units: None, is_fresh: false, is_before_a_fill: false });
        };
        let row = holding(reading, contract, product);
        // A row of a contract outside today's list cannot be told from another, so nothing found there means nothing.
        let is_known = !reading.unread.contains(contract)
            && market.list.find(contract).is_some()
            && (row.is_some() || reading.is_complete)
            && !self.is_doubted(reading);
        Some(AtBroker {
            row,
            units: is_known.then_some(row.map_or(0, |row| row.units)),
            is_fresh: reading.is_fresh(market.now),
            is_before_a_fill: is_before(reading, order),
        })
    }

    fn order(&self, contract: &TradedContract, product: Product) -> OrderState {
        self.orders.get(&(contract.clone(), product)).copied().unwrap_or_default()
    }
}

impl AtBroker<'_> {
    fn result_today(&self) -> Option<Decimal> {
        if !self.is_fresh || self.units.is_none() {
            return None;
        }
        self.row.map_or(Some(Decimal::ZERO), |row| row.result_today)
    }
}

fn holding<'r>(reading: &'r BrokerReading, contract: &TradedContract, product: Product) -> Option<&'r BrokerHolding> {
    reading.holdings.iter().find(|row| row.product == product && row.contract == *contract)
}

fn result_of(reading: &BrokerReading, contract: &TradedContract, product: Product) -> Option<Decimal> {
    holding(reading, contract, product).map_or(Some(Decimal::ZERO), |row| row.result_today)
}

/// Rule 3: the answer may not show the last fill yet.
fn is_before(reading: &BrokerReading, order: OrderState) -> bool {
    order.last_fill_at.is_some_and(|filled| reading.read_at <= filled)
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::contract_list::ListedContract;
    use crate::master_file::Kind;
    use crate::mirroring::{Contract, Multiple, Rounding, Segment, Size};

    /// 29 Dec 2026, 11:00 IST, and seconds from there.
    fn at(second: i64) -> Timestamp {
        let start: Timestamp = "2026-12-29T05:30:00Z".parse().unwrap();
        Timestamp::from_second(start.as_second() + second).unwrap()
    }

    fn future(symbol: &str) -> TradedContract {
        let kind = Kind::Future { expiry: date(2026, 12, 29) };
        TradedContract { segment: Segment::NseFo, symbol: symbol.to_owned(), kind }
    }

    fn share(symbol: &str, series: &str) -> TradedContract {
        TradedContract {
            segment: Segment::NseCash,
            symbol: symbol.to_owned(),
            kind: Kind::Share { series: series.to_owned() },
        }
    }

    fn listed(contract: TradedContract, number: u64, lot: i64) -> ListedContract {
        let sizes = Contract::new(lot, Decimal::new(5, 2), None).unwrap();
        ListedContract { name: contract.to_string(), contract, number, sizes }
    }

    fn twice() -> ClientSettings {
        ClientSettings {
            is_on: true,
            size: Size::Multiple(Multiple::new(Decimal::TWO).unwrap()),
            rounding: Rounding::Down,
            at_least_one_lot: false,
            largest_position: None,
            largest_order: None,
            segments: [Segment::NseFo, Segment::NseCash].into(),
            products: Product::ALL.into(),
            other_product: None,
        }
    }

    fn holds(contract: TradedContract, product: Product, held: i64) -> AppPosition {
        AppPosition {
            contract,
            product,
            traded_as: None,
            position: ClientPosition { held, target: held, is_waiting: false },
            ledger: Ledger { units: held, average: Decimal::from(100), closed_today: Decimal::from(50) },
            left_open: 0,
            waits_for: None,
        }
    }

    fn at_broker(contract: TradedContract, product: Product, units: i64) -> BrokerHolding {
        BrokerHolding {
            contract,
            product,
            units,
            average_price: Some(Decimal::from(99)),
            result_today: Some(Decimal::from(units)),
        }
    }

    /// One moment, read two seconds ago.
    struct Moment {
        settings: ClientSettings,
        master: Vec<NetPosition>,
        app: Vec<AppPosition>,
        orders: BTreeMap<(TradedContract, Product), OrderState>,
        reading: Option<BrokerReading>,
        list: ContractList,
        prices: BTreeMap<TradedContract, Decimal>,
    }

    impl Moment {
        fn new(master: i64, app: Vec<AppPosition>, broker: Vec<BrokerHolding>) -> Self {
            let result_today = broker.iter().map(|row| row.result_today).sum();
            let contracts = [
                listed(future("NIFTY"), 1, 65),
                listed(future("BANKNIFTY"), 2, 30),
                listed(share("RELIANCE", "EQ"), 3, 1),
            ];
            Self {
                settings: twice(),
                master: vec![NetPosition { contract: future("NIFTY"), product: Product::Nrml, units: master }],
                app,
                orders: BTreeMap::new(),
                reading: Some(BrokerReading {
                    read_at: at(-2),
                    holdings: broker,
                    unread: BTreeSet::new(),
                    is_complete: true,
                    not_shown: 0,
                    is_any_unlisted: false,
                    empty_since: None,
                    result_today,
                }),
                list: ContractList::new(contracts),
                prices: [(future("NIFTY"), Decimal::from(102))].into(),
            }
        }

        fn order(mut self, product: Product, is_on_its_way: bool, filled: Option<i64>) -> Self {
            let state = OrderState { is_on_its_way, last_fill_at: filled.map(at) };
            self.orders.insert((future("NIFTY"), product), state);
            self
        }

        fn market(&self) -> Market<'_> {
            Market { list: &self.list, prices: &self.prices, now: at(0) }
        }

        fn client(&self, read: ReadFrom<'static>) -> ClientNow<'_> {
            ClientNow { settings: &self.settings, app: &self.app, orders: &self.orders, read }
        }

        fn live(&self) -> ClientNow<'_> {
            ClientNow { read: ReadFrom::Broker(self.reading.as_ref()), ..self.client(ReadFrom::AppOnly) }
        }

        fn live_rows(&self) -> Vec<ClientRow> {
            self.live().rows(&self.master, &self.market())
        }

        fn test_rows(&self) -> Vec<ClientRow> {
            self.client(ReadFrom::AppOnly).rows(&self.master, &self.market())
        }
    }

    const NRML: Product = Product::Nrml;

    fn nifty(held: i64) -> AppPosition {
        holds(future("NIFTY"), NRML, held)
    }

    fn standings(rows: &[ClientRow]) -> Vec<Standing> {
        rows.iter().map(ClientRow::standing).collect()
    }

    #[test]
    fn rule_1_in_test_the_apps_count_is_what_the_client_has() {
        let moment = Moment::new(65, vec![nifty(130)], vec![at_broker(future("NIFTY"), NRML, 65)]);
        let rows = moment.test_rows();
        assert_eq!((standings(&rows), rows[0].last_known), (vec![Standing::Matches], Some(130)));
        assert_eq!(standings(&moment.live_rows()), [Standing::Missing(65)]);
    }

    #[test]
    fn rule_3_an_empty_list_is_doubted_while_the_app_counts_something() {
        let mut moment = Moment::new(65, vec![nifty(130)], vec![]);
        let empty_for = |moment: &mut Moment, seconds: i64| {
            moment.reading.as_mut().unwrap().empty_since = Some(at(-2 - seconds));
        };
        empty_for(&mut moment, 5);
        let rows = moment.live_rows();
        assert_eq!((standings(&rows), rows[0].last_known), (vec![Standing::NotRead], None));
        assert_eq!(moment.live().result_today(&moment.market()), None);
        empty_for(&mut moment, 30);
        assert_eq!(standings(&moment.live_rows()), [Standing::Missing(130)]);
        assert_eq!(moment.live().result_today(&moment.market()), Some(Decimal::ZERO));
        // What was left open must stand there too.
        let mut left = Moment::new(0, vec![AppPosition { left_open: 130, ..nifty(0) }], vec![]);
        empty_for(&mut left, 5);
        assert_eq!(standings(&left.live_rows()), [Standing::NotRead]);
        // Where nothing is counted, nothing is what the broker should say.
        let mut fresh = Moment::new(65, vec![], vec![]);
        empty_for(&mut fresh, 5);
        assert_eq!(standings(&fresh.live_rows()), [Standing::Waits]);
    }

    #[test]
    fn a_row_without_its_contract_leaves_what_is_not_listed_unknown() {
        let mut moment = Moment::new(65, vec![nifty(130)], vec![]);
        moment.reading.as_mut().unwrap().is_complete = false;
        assert_eq!(standings(&moment.live_rows()), [Standing::NotRead]);
        let mut moment = Moment::new(65, vec![nifty(130)], vec![at_broker(future("NIFTY"), NRML, 130)]);
        moment.reading.as_mut().unwrap().is_complete = false;
        assert_eq!(standings(&moment.live_rows()), [Standing::Matches]);
    }

    #[test]
    fn rule_3_an_old_answer_is_shown_but_not_used() {
        let mut moment = Moment::new(65, vec![nifty(130)], vec![at_broker(future("NIFTY"), NRML, 65)]);
        moment.reading.as_mut().unwrap().read_at = at(-31);
        let rows = moment.live_rows();
        assert_eq!((rows[0].standing(), rows[0].last_known, rows[0].result_today), (Standing::NotRead, Some(65), None));
        assert_eq!(moment.live().result_today(&moment.market()), None);
        moment.reading = None;
        let rows = moment.live_rows();
        assert_eq!((rows[0].standing(), rows[0].last_known), (Standing::NotRead, None));
    }

    #[test]
    fn rule_3_an_answer_from_before_the_last_fill_waits_for_the_next_one() {
        let of = |filled| Moment::new(65, vec![nifty(130)], vec![]).order(NRML, false, Some(filled)).live_rows();
        assert_eq!(standings(&of(-1)), [Standing::OnItsWay]);
        assert_eq!(standings(&of(-3)), [Standing::Missing(130)]);
    }

    #[test]
    fn a_row_that_cannot_be_read_is_not_nothing() {
        let mut moment = Moment::new(65, vec![nifty(130)], vec![]);
        moment.reading.as_mut().unwrap().unread.insert(future("NIFTY"));
        assert_eq!(standings(&moment.live_rows()), [Standing::NotRead]);
        let moment = Moment::new(0, vec![holds(future("SENSEX"), NRML, 20)], vec![]);
        assert_eq!(standings(&moment.live_rows()), [Standing::NotRead], "a contract outside today's list");
    }

    #[test]
    fn rule_4_delivery_shares_go_by_the_apps_count() {
        let mut moment = Moment::new(0, vec![holds(share("RELIANCE", ""), Product::Cnc, 20)], vec![]);
        moment.master[0] = NetPosition { contract: share("RELIANCE", "EQ"), product: Product::Cnc, units: 10 };
        let rows = moment.live_rows();
        assert_eq!((standings(&rows), rows[0].result_today), (vec![Standing::Matches], Some(Decimal::ZERO)));
        assert_eq!(rows[0].contract, share("RELIANCE", ""), "the count is found under the name it has");
        // On the day it was bought the broker lists it. That is not a position the client opened alone.
        moment.reading.as_mut().unwrap().holdings = vec![at_broker(share("RELIANCE", "EQ"), Product::Cnc, 20)];
        assert_eq!(standings(&moment.live_rows()), [Standing::Matches]);
    }

    #[test]
    fn rule_5_what_the_client_opened_alone_stands_apart() {
        let broker = vec![at_broker(future("BANKNIFTY"), NRML, 30), at_broker(future("NIFTY"), NRML, 130)];
        let rows = Moment::new(65, vec![nifty(130)], broker).live_rows();
        let seen: Vec<_> =
            rows.iter().map(|row| (row.key.is_own, row.contract.symbol.as_str(), row.standing())).collect();
        assert_eq!(seen, [(false, "NIFTY", Standing::Matches), (true, "BANKNIFTY", Standing::ClientsOwn)]);
    }

    /// The app has a line for the contract although it never opened anything there.
    fn waits(contract: &str) -> AppPosition {
        let position = ClientPosition { held: 0, target: 0, is_waiting: true };
        AppPosition { position, ..holds(future(contract), NRML, 0) }
    }

    #[test]
    fn rule_5_it_stands_apart_also_where_the_app_knows_the_contract() {
        let is_own = |moment: &Moment| {
            let rows = moment.live_rows();
            assert_eq!(rows.len(), 1);
            (rows[0].key.is_own, rows[0].standing())
        };
        let own_65 = || vec![at_broker(future("NIFTY"), NRML, 65)];
        // The master traded it while the client was switched off.
        let mut off = Moment::new(65, vec![waits("NIFTY")], own_65());
        off.settings.is_on = false;
        assert_eq!(is_own(&off), (true, Standing::ClientsOwn));
        // A person closed it here, and the client opened it again.
        let again = Moment::new(0, vec![waits("NIFTY")], own_65()).order(NRML, false, Some(-600));
        assert_eq!(is_own(&again), (true, Standing::ClientsOwn));
        // While the master holds it, the client should have it: rule 17.
        assert_eq!(is_own(&Moment::new(65, vec![waits("NIFTY")], own_65())), (false, Standing::Missing(65)));
        // Right after the Close the broker still shows it.
        let closed = Moment::new(0, vec![waits("NIFTY")], own_65()).order(NRML, false, Some(-1));
        assert_eq!(is_own(&closed), (false, Standing::OnItsWay));
    }

    #[test]
    fn rule_6_the_clients_own_trade_in_the_same_contract_is_too_many_for_the_day() {
        let own_65 = || vec![at_broker(future("NIFTY"), NRML, 65)];
        let closed_today = Moment::new(0, vec![nifty(0)], own_65()).order(NRML, false, Some(-600));
        assert_eq!(standings(&closed_today.live_rows()), [Standing::TooMany(65)]);
        let closed_yesterday = Moment::new(0, vec![nifty(0)], own_65()).order(NRML, false, Some(-86_400));
        assert_eq!(standings(&closed_yesterday.live_rows()), [Standing::ClientsOwn]);
    }

    #[test]
    fn rule_7_a_client_that_came_later_waits() {
        let rows = Moment::new(65, vec![], vec![]).live_rows();
        assert_eq!((standings(&rows), rows[0].waits_for), (vec![Standing::Waits], WaitsFor::JoinedLater));
        let waiting = ClientPosition { held: 0, target: 0, is_waiting: true };
        let closed = AppPosition { position: waiting, waits_for: Some(WaitsFor::ClosedByHand), ..nifty(0) };
        assert_eq!(Moment::new(65, vec![closed], vec![]).live_rows()[0].waits_for, WaitsFor::ClosedByHand);
    }

    #[test]
    fn what_was_left_open_is_still_what_the_client_has_in_test() {
        let position = ClientPosition { held: 0, target: 0, is_waiting: true };
        let left = AppPosition { position, left_open: 130, ..nifty(130) };
        let moment = Moment::new(0, vec![left], vec![at_broker(future("NIFTY"), NRML, 130)]);
        for rows in [moment.test_rows(), moment.live_rows()] {
            assert_eq!((standings(&rows), rows[0].last_known), (vec![Standing::TooMany(130)], Some(130)));
        }
        assert!(moment.client(ReadFrom::AppOnly).has_positions());
        assert_eq!(moment.client(ReadFrom::AppOnly).result_today(&moment.market()), Some(Decimal::from(310)));
    }

    #[test]
    fn rule_8_the_result_is_the_brokers_in_live_and_worked_out_in_test() {
        let moment = Moment::new(65, vec![nifty(130)], vec![at_broker(future("NIFTY"), NRML, 130)]);
        assert_eq!(moment.live_rows()[0].result_today, Some(Decimal::from(130)));
        assert_eq!(moment.live().result_today(&moment.market()), Some(Decimal::from(130)));
        // 50 booked, and 130 units bought at 100 that stand at 102.
        assert_eq!(moment.test_rows()[0].result_today, Some(Decimal::from(310)));
        assert_eq!(moment.client(ReadFrom::AppOnly).result_today(&moment.market()), Some(Decimal::from(310)));
    }

    #[test]
    fn rule_8_without_a_price_the_total_is_not_known() {
        let mut moment = Moment::new(65, vec![nifty(130), holds(future("BANKNIFTY"), NRML, 0)], vec![]);
        moment.prices.clear();
        let results: Vec<_> = moment.test_rows().iter().map(|row| row.result_today).collect();
        assert_eq!(results, [None]);
        assert_eq!(moment.client(ReadFrom::AppOnly).result_today(&moment.market()), None);
    }

    #[test]
    fn a_contract_that_is_not_mirrored_to_the_client_has_no_row() {
        let mut moment = Moment::new(65, vec![], vec![]);
        moment.settings.segments = [Segment::NseCash].into();
        assert_eq!(moment.live_rows(), []);
        moment.app = vec![nifty(130)];
        moment.reading.as_mut().unwrap().holdings = vec![at_broker(future("NIFTY"), NRML, 130)];
        assert_eq!(standings(&moment.live_rows()), [Standing::NotMirrored], "opened before the segment was taken out");
    }

    #[test]
    fn two_products_of_the_master_that_the_client_trades_as_one_share_the_brokers_number() {
        let app = vec![nifty(130), holds(future("NIFTY"), Product::Mis, -65)];
        let of = |units| {
            let mut moment = Moment::new(65, app.clone(), vec![at_broker(future("NIFTY"), Product::Mis, units)]);
            moment.settings.other_product = Some(Product::Mis);
            moment.settings.size = Size::Multiple(Multiple::new(Decimal::ONE).unwrap());
            moment.master[0].units = 130;
            moment.master.push(NetPosition { product: Product::Mis, units: -65, ..moment.master[0].clone() });
            moment.live_rows()
        };
        assert_eq!(standings(&of(65)), [Standing::Matches, Standing::Matches]);
        let rows = of(0);
        assert_eq!(standings(&rows), [Standing::Missing(65), Standing::Matches]);
        assert_eq!(rows.iter().map(|row| row.last_known.unwrap()).sum::<i64>(), 0);
    }

    #[test]
    fn a_position_stays_in_the_product_it_was_opened_in() {
        let mut moment = Moment::new(65, vec![nifty(130)], vec![at_broker(future("NIFTY"), NRML, 130)]);
        moment.settings.other_product = Some(Product::Mis);
        let as_nrml = AppPosition { traded_as: Some(NRML), ..nifty(130) };
        // Without that the app would look for it under MIS, and the client's NRML would look like its own.
        assert_eq!(standings(&moment.live_rows()), [Standing::Missing(130), Standing::ClientsOwn]);
        moment.app = vec![as_nrml];
        let rows = moment.live_rows();
        assert_eq!((standings(&rows), rows[0].traded_as), (vec![Standing::Matches], NRML));
    }

    #[test]
    fn a_contract_that_left_the_list_is_named_so() {
        let moment = Moment::new(0, vec![holds(future("SENSEX"), NRML, 20)], vec![]);
        assert_eq!(standings(&moment.test_rows()), [Standing::NotListed]);
    }

    #[test]
    fn an_order_on_its_way_stops_the_comparison() {
        let moment = Moment::new(65, vec![nifty(130)], vec![]).order(NRML, true, None);
        assert_eq!(standings(&moment.live_rows()), [Standing::OnItsWay]);
        assert_eq!(standings(&moment.test_rows()), [Standing::OnItsWay]);
    }

    #[test]
    fn a_limit_is_watched_while_the_client_holds_anything() {
        let has = |app, broker| Moment::new(0, app, broker).live().has_positions();
        assert!(!has(vec![nifty(0)], vec![at_broker(future("NIFTY"), NRML, 0)]));
        assert!(has(vec![], vec![at_broker(future("BANKNIFTY"), NRML, -30)]) && has(vec![nifty(65)], vec![]));
    }
}
