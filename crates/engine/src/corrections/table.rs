//! All clients of one master at one moment, the lines a button asks for, and the check of what a person confirmed.
//! Nothing here reads or sends anything.

use std::collections::BTreeMap;

use domain::corrections::{
    AppPosition, BrokerReading, Checks, ClientNow, ClientRow, CloseBy, Market, Move, NetPosition, NotSent, OrderState,
    Preview, ReadFrom, RowKey, Standing, is_still,
};
use domain::ist::ist;
use domain::master_file::TradedContract;
use domain::mirroring::{ClientSettings, MirrorRules, Product};
use jiff::Timestamp;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::platform::config::Mode;

/// What the engine knows about one client.
#[derive(Debug, Clone)]
pub struct ClientFacts {
    pub id: i64,
    pub name: String,
    /// Such as "TC0101", or "PRO of the dealer".
    pub account: String,
    /// Such as "2x" or "3 lots".
    pub size: String,
    pub settings: ClientSettings,
    pub app: Vec<AppPosition>,
    /// By contract, as today's list writes it, and the client's product.
    pub orders: BTreeMap<(TradedContract, Product), OrderState>,
    /// What the client made today under a master that it stood under before. In LIVE the broker's result holds it.
    pub closed_elsewhere: Decimal,
    /// The broker's last answer. Not used in TEST.
    pub reading: Option<BrokerReading>,
    /// When that answer came. A slow broker gives one that is some seconds old already, and there is no newer one.
    pub answered_at: Option<Timestamp>,
    /// Why there is no newer answer.
    pub trouble: Option<ReadTrouble>,
    /// Why it gets nothing new now: a limit or a refused order stopped it.
    pub opens: Result<(), NotSent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadTrouble {
    pub since: Timestamp,
    pub words: String,
}

/// Which button was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Correct,
    Close,
}

/// One contract of one client, one contract of all clients, all of one client, or everything. Without a master it is for
/// the clients of every one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Ask {
    pub what: What,
    pub master_id: Option<i64>,
    pub client_id: Option<i64>,
    pub key: Option<String>,
}

/// One line as the person confirmed it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Confirmed {
    pub client_id: i64,
    pub key: String,
    pub from: i64,
    pub to: i64,
}

/// Where the clients' positions come from (rule 1): in TEST the app's own count, in LIVE the broker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    App,
    Broker,
}

/// What is the same for all clients.
#[derive(Debug, Clone, Copy)]
pub struct Moment<'a> {
    pub mode: Mode,
    pub source: Source,
    pub master: &'a [NetPosition],
    pub market: Market<'a>,
    pub rules: &'a MirrorRules,
    /// Rule 19: why Correct sends no order now.
    pub door: Result<(), NotSent>,
}

/// One client with its rows.
#[derive(Debug, Clone)]
pub struct ClientTable<'a> {
    pub facts: &'a ClientFacts,
    pub rows: Vec<ClientRow>,
    now: ClientNow<'a>,
}

/// The whole page.
#[derive(Debug, Clone)]
pub struct Table<'a> {
    pub moment: Moment<'a>,
    pub clients: Vec<ClientTable<'a>>,
}

/// What one button would do to one position.
#[derive(Debug, Clone)]
pub struct Line<'t> {
    pub client: &'t ClientTable<'t>,
    pub row: &'t ClientRow,
    pub at: Move,
    /// None when only the count is set right.
    pub order: Result<Option<Preview>, NotSent>,
}

/// How a row is named in a command. Nobody takes it apart: it is found by naming the rows again.
pub fn key_of(row: &ClientRow) -> String {
    key(row.key.is_own, &row.key.contract, row.key.product)
}

pub fn key(is_own: bool, contract: &TradedContract, product: Product) -> String {
    let own = if is_own { "own " } else { "" };
    format!("{own}{} {contract} {}", contract.segment.words(), product.words())
}

impl Ask {
    /// "Close all positions" (rule 15).
    pub const EVERYTHING: Self = Self { what: What::Close, master_id: None, client_id: None, key: None };
}

impl<'a> ClientTable<'a> {
    fn new(facts: &'a ClientFacts, moment: &Moment<'a>) -> Self {
        let read = match moment.source {
            Source::App => ReadFrom::AppOnly,
            Source::Broker => ReadFrom::Broker(facts.reading.as_ref()),
        };
        let now = ClientNow { settings: &facts.settings, app: &facts.app, orders: &facts.orders, read };
        Self { facts, rows: now.rows(moment.master, &moment.market), now }
    }

    pub fn result_today(&self, moment: &Moment<'_>) -> Option<Decimal> {
        let result = self.now.result_today(&moment.market)?;
        Some(if moment.source == Source::App { result + self.facts.closed_elsewhere } else { result })
    }

    pub fn has_positions(&self) -> bool {
        self.now.has_positions()
    }

    /// Whether the broker's last answer is not believed yet.
    pub fn is_doubted(&self) -> bool {
        self.facts.reading.as_ref().is_some_and(|reading| self.now.is_doubted(reading))
    }

    /// Whether the app counts a position of its own where this one of the client would be counted.
    fn is_held_apart(&self, row: &ClientRow) -> bool {
        row.key.is_own && self.rows.iter().any(|other| other.key == RowKey { is_own: false, ..row.key.clone() })
    }
}

impl<'a> Table<'a> {
    pub fn new(moment: Moment<'a>, clients: &'a [ClientFacts]) -> Self {
        Self { clients: clients.iter().map(|facts| ClientTable::new(facts, &moment)).collect(), moment }
    }

    /// How many positions of the clients are not what they should be. One that waits is not one of them.
    pub fn differences(&self) -> usize {
        let rows = self.clients.iter().flat_map(|client| &client.rows);
        rows.filter(|row| row.standing().is_difference()).count()
    }

    /// The lines of one press, those that make a position smaller first (rule 12). A list leaves out what is right as
    /// it is; a single position is answered in any case.
    pub fn lines(&self, ask: &Ask) -> Vec<Line<'_>> {
        let clients = self.clients.iter().filter(|client| ask.client_id.is_none_or(|id| id == client.facts.id));
        let mut lines: Vec<Line<'_>> = clients
            .flat_map(|client| client.rows.iter().map(move |row| (client, row)))
            .filter(|(_, row)| is_asked(ask, row))
            .map(|(client, row)| self.line(ask.what, client, row))
            .collect();
        lines.sort_by_key(|line| line.at.opens());
        lines
    }

    /// Rule 10: looks at a confirmed line again, right before it is sent.
    pub fn check(&self, what: What, confirmed: &Confirmed) -> Result<Line<'_>, NotSent> {
        let client = self.clients.iter().find(|client| client.facts.id == confirmed.client_id);
        let client = client.ok_or(NotSent::Nothing)?;
        let row = client.rows.iter().find(|row| key_of(row) == confirmed.key).ok_or(NotSent::Nothing)?;
        is_still(Move { from: confirmed.from, to: confirmed.to }, goal(what, row)?)?;
        let line = self.line(what, client, row);
        match line.order {
            Ok(_) => Ok(line),
            Err(why) => Err(why),
        }
    }

    /// A position that the app counts, by its name, for "I closed this myself" (rule 16).
    pub fn counted_line(&self, client_id: i64, key: &str) -> Option<Line<'_>> {
        let client = self.clients.iter().find(|client| client.facts.id == client_id)?;
        let is_it = |row: &&ClientRow| key_of(row) == key && row.compared.counted() != 0;
        client.rows.iter().find(is_it).map(|row| self.line(What::Close, client, row))
    }

    /// What a limit closes at once for one client (rule 27): only what the app opened.
    pub fn closed_at_limit(&self, client_id: i64) -> Vec<Line<'_>> {
        let client = self.clients.iter().find(|client| client.facts.id == client_id);
        let rows = client.into_iter().flat_map(|client| client.rows.iter().map(move |row| (client, row)));
        rows.filter(|(_, row)| !row.key.is_own && row.compared.counted() != 0)
            .map(|(client, row)| self.made(client, row, row.compared.close(CloseBy::Limit), 0, self.moment.door))
            .collect()
    }

    fn line<'t>(&'t self, what: What, client: &'t ClientTable<'t>, row: &'t ClientRow) -> Line<'t> {
        let (to, door) = match what {
            What::Correct => (row.compared.should.unwrap_or(0), self.moment.door),
            What::Close => (0, Ok(())),
        };
        self.made(client, row, goal(what, row), to, door)
    }

    /// `to` is shown when the move cannot be made.
    fn made<'t>(
        &'t self,
        client: &'t ClientTable<'t>,
        row: &'t ClientRow,
        goal: Result<Move, NotSent>,
        to: i64,
        door: Result<(), NotSent>,
    ) -> Line<'t> {
        let shown = Move { from: row.last_known.unwrap_or(row.compared.counted()), to };
        let market = &self.moment.market;
        let now = market.now.to_zoned_datetime(ist()).time();
        let checks = Checks {
            contract: market.list.find(&row.key.contract).map(|listed| &listed.sizes),
            last_price: row.last_price,
            limit_percent: self.moment.rules.limit_percent,
            is_intraday_over: self.moment.rules.intraday_stops.is_past(row.key.contract.segment, row.traded_as, now),
            opens: client.facts.opens,
            door,
        };
        let goal = if client.is_held_apart(row) { Err(NotSent::HeldApart) } else { goal };
        Line { client, row, at: goal.unwrap_or(shown), order: goal.and_then(|at| Preview::of(at, &checks)) }
    }
}

fn goal(what: What, row: &ClientRow) -> Result<Move, NotSent> {
    match what {
        What::Correct => row.compared.correct(),
        What::Close => row.compared.close(CloseBy::Person),
    }
}

fn is_asked(ask: &Ask, row: &ClientRow) -> bool {
    let is_named = ask.key.as_ref().is_none_or(|key| *key == key_of(row));
    if ask.client_id.is_some() && ask.key.is_some() {
        return is_named;
    }
    let holds = row.last_known.unwrap_or(row.compared.counted()) != 0;
    is_named
        && match ask.what {
            What::Correct => row.standing().is_difference(),
            // Rule 15: what a client opened alone stays, unless its own line is pressed.
            What::Close => !row.key.is_own && (holds || row.standing() == Standing::OnItsWay),
        }
}

impl Line<'_> {
    /// How many orders go out for it; the exchange and the client's largest order can need more than one.
    pub fn orders(&self, moment: &Moment<'_>) -> usize {
        let listed = moment.market.list.find(&self.row.key.contract);
        listed.map_or(0, |listed| self.at.plan(&self.client.facts.settings, &listed.sizes).orders().len())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use domain::contract_list::{ContractList, ListedContract};
    use domain::corrections::BrokerHolding;
    use domain::master_file::Kind;
    use domain::mirroring::{ClientPosition, Contract, Ledger, Multiple, Rounding, Segment, Size};
    use jiff::civil::date;
    use rust_decimal_macros::dec;

    use super::*;

    pub(in crate::corrections) const NRML: Product = Product::Nrml;

    pub(in crate::corrections) fn future(symbol: &str) -> TradedContract {
        let kind = Kind::Future { expiry: date(2026, 12, 29) };
        TradedContract { segment: Segment::NseFo, symbol: symbol.to_owned(), kind }
    }

    fn at(second: i64) -> Timestamp {
        // 28 Dec 2026, 11:00 IST.
        Timestamp::from_second(1_798_435_800 + second).unwrap()
    }

    /// The master holds NIFTY +65 and BANKNIFTY -30; NIFTY costs 212.60 and BANKNIFTY 480.
    pub(in crate::corrections) struct Day {
        master: Vec<NetPosition>,
        list: ContractList,
        prices: BTreeMap<TradedContract, Decimal>,
        rules: MirrorRules,
        pub source: Source,
        pub door: Result<(), NotSent>,
        pub clients: Vec<ClientFacts>,
    }

    impl Day {
        pub fn new(clients: Vec<ClientFacts>) -> Self {
            let master = [("NIFTY", 65), ("BANKNIFTY", -30)].map(|(symbol, units)| NetPosition {
                contract: future(symbol),
                product: NRML,
                units,
            });
            let listed = |symbol, number, lot| {
                let sizes = Contract::new(lot, dec!(0.05), Some(lot * 2 + 1)).unwrap();
                ListedContract { contract: future(symbol), number, name: format!("{symbol}26DECFUT"), sizes }
            };
            Self {
                master: master.into(),
                list: ContractList::new([
                    listed("NIFTY", 1, 65),
                    listed("BANKNIFTY", 2, 30),
                    listed("FINNIFTY", 3, 60),
                ]),
                prices: [(future("NIFTY"), dec!(212.60)), (future("BANKNIFTY"), dec!(480))].into(),
                rules: MirrorRules::default(),
                source: Source::Broker,
                door: Ok(()),
                clients,
            }
        }

        pub fn table(&self) -> Table<'_> {
            let moment = Moment {
                mode: Mode::Test,
                source: self.source,
                master: &self.master,
                market: Market { list: &self.list, prices: &self.prices, now: at(0) },
                rules: &self.rules,
                door: self.door,
            };
            Table::new(moment, &self.clients)
        }
    }

    /// A client with the size 1x. The app gave it `held`, and the broker shows `has`, two seconds ago.
    pub(in crate::corrections) fn client(id: i64, held: &[(&str, i64)], has: &[(&str, i64)]) -> ClientFacts {
        let app = held.iter().map(|(symbol, held)| AppPosition {
            contract: future(symbol),
            product: NRML,
            traded_as: None,
            position: ClientPosition { held: *held, target: *held, is_waiting: false },
            ledger: Ledger { units: *held, average: dec!(200), closed_today: Decimal::ZERO },
            left_open: 0,
            waits_for: None,
        });
        let holdings = has.iter().map(|(symbol, units)| BrokerHolding {
            contract: future(symbol),
            product: NRML,
            units: *units,
            average_price: Some(dec!(201.5)),
            result_today: Some(Decimal::from(units * 10)),
        });
        let holdings: Vec<_> = holdings.collect();
        let result_today = holdings.iter().map(|row| row.result_today).sum();
        ClientFacts {
            id,
            name: format!("Client {id}"),
            account: format!("TC010{id}"),
            size: "1x".to_owned(),
            settings: ClientSettings {
                is_on: true,
                size: Size::Multiple(Multiple::new(Decimal::ONE).unwrap()),
                rounding: Rounding::Down,
                at_least_one_lot: false,
                largest_position: None,
                largest_order: None,
                segments: [Segment::NseFo].into(),
                products: [NRML, Product::Mis].into(),
                other_product: None,
            },
            app: app.collect(),
            orders: BTreeMap::new(),
            closed_elsewhere: Decimal::ZERO,
            reading: Some(BrokerReading {
                read_at: at(-2),
                holdings,
                unread: [].into(),
                is_complete: true,
                not_shown: 0,
                is_any_unlisted: false,
                empty_since: None,
                result_today,
            }),
            answered_at: Some(at(-1)),
            trouble: None,
            opens: Ok(()),
        }
    }

    const RIGHT: [(&str, i64); 2] = [("NIFTY", 65), ("BANKNIFTY", -30)];

    fn all(what: What) -> Ask {
        Ask { what, master_id: None, client_id: None, key: None }
    }

    fn one(what: What, client_id: i64, key: String) -> Ask {
        Ask { client_id: Some(client_id), key: Some(key), ..all(what) }
    }

    fn moves(lines: &[Line<'_>]) -> Vec<(i64, String, i64, i64)> {
        let of = |line: &Line<'_>| (line.client.facts.id, line.row.contract.symbol.clone(), line.at.from, line.at.to);
        lines.iter().map(of).collect()
    }

    fn refused(line: &Line<'_>) -> NotSent {
        line.order.clone().unwrap_err()
    }

    #[test]
    fn rule_12_correct_all_takes_only_the_differences_and_closes_first() {
        let day = Day::new(vec![
            client(1, &RIGHT, &RIGHT),
            client(2, &RIGHT, &[("BANKNIFTY", -30)]),
            client(3, &RIGHT, &[("NIFTY", 130), ("BANKNIFTY", -30), ("FINNIFTY", 60)]),
            client(4, &[], &[]),
        ]);
        let table = day.table();
        let lines = table.lines(&all(What::Correct));
        assert_eq!(moves(&lines), [(3, "NIFTY".into(), 130, 65), (2, "NIFTY".into(), 0, 65)]);
        assert_eq!(table.differences(), 2);
        assert!(lines.iter().all(|line| line.order.is_ok()), "client 1 is right, and client 4 waits");
    }

    #[test]
    fn rule_7_correct_brings_in_a_client_that_waits_when_its_line_is_pressed() {
        let day = Day::new(vec![client(4, &[], &[])]);
        let table = day.table();
        let ask = one(What::Correct, 4, key(false, &future("BANKNIFTY"), NRML));
        assert_eq!(moves(&table.lines(&ask)), [(4, "BANKNIFTY".into(), 0, -30)]);
    }

    #[test]
    fn rule_15_close_all_leaves_what_a_client_opened_alone() {
        let broker = [("NIFTY", 65), ("BANKNIFTY", -30), ("FINNIFTY", 60)];
        let day = Day::new(vec![client(1, &RIGHT, &broker), client(2, &RIGHT, &RIGHT)]);
        let table = day.table();
        assert_eq!(table.lines(&all(What::Close)).len(), 4);
        let of_client = Ask { client_id: Some(1), ..all(What::Close) };
        assert_eq!(moves(&table.lines(&of_client)), [(1, "BANKNIFTY".into(), -30, 0), (1, "NIFTY".into(), 65, 0)]);
        // Its own line is another matter, but without a price nothing goes.
        let own = table.lines(&one(What::Close, 1, key(true, &future("FINNIFTY"), NRML)));
        assert_eq!((moves(&own), refused(&own[0])), (vec![(1, "FINNIFTY".into(), 60, 0)], NotSent::NoPrice));
    }

    #[test]
    fn rule_5_a_position_of_the_client_is_not_closed_where_the_app_counts_another() {
        // The master's NRML goes to the client as MIS, and the client opened NRML of the same contract alone. An order for
        // that one would be counted for the position of the app.
        let mut both = client(1, &[("NIFTY", 65)], &[("NIFTY", 130)]);
        both.settings.other_product = Some(Product::Mis);
        let holdings = &mut both.reading.as_mut().unwrap().holdings;
        holdings.push(BrokerHolding { product: Product::Mis, units: 65, ..holdings[0].clone() });
        let day = Day::new(vec![both]);
        let table = day.table();
        let close = |is_own| table.lines(&one(What::Close, 1, key(is_own, &future("NIFTY"), NRML)));
        assert_eq!(
            (moves(&close(true)), refused(&close(true)[0])),
            (vec![(1, "NIFTY".into(), 130, 0)], NotSent::HeldApart)
        );
        assert_eq!((moves(&close(false)), close(false)[0].order.is_ok()), (vec![(1, "NIFTY".into(), 65, 0)], true));
    }

    #[test]
    fn rule_8_in_test_the_result_under_an_earlier_master_counts() {
        let mut day = Day::new(vec![ClientFacts { closed_elsewhere: dec!(1000), ..client(1, &RIGHT, &RIGHT) }]);
        let result = |day: &Day| {
            let table = day.table();
            table.clients[0].result_today(&table.moment)
        };
        let of_broker = Some(dec!(350));
        assert_eq!(result(&day), of_broker, "the broker's number has everything of the day");
        day.source = Source::App;
        // NIFTY 65 bought at 200 stands at 212.60, BANKNIFTY 30 sold at 200 at 480.
        assert_eq!(result(&day), Some(dec!(1000) + dec!(819) - dec!(8400)));
    }

    #[test]
    fn a_client_that_cannot_be_read_stands_in_the_list_with_the_reason() {
        let mut silent = client(1, &RIGHT, &RIGHT);
        silent.reading.as_mut().unwrap().read_at = at(-60);
        let day = Day::new(vec![silent]);
        let table = day.table();
        let lines = table.lines(&all(What::Close));
        assert_eq!(moves(&lines), [(1, "BANKNIFTY".into(), -30, 0), (1, "NIFTY".into(), 65, 0)]);
        assert!(lines.iter().all(|line| refused(line) == NotSent::NotRead));
        assert!(table.lines(&all(What::Correct)).is_empty(), "no difference is known");
    }

    #[test]
    fn rule_10_what_a_person_confirmed_is_looked_at_again() {
        let day = Day::new(vec![client(2, &RIGHT, &[("BANKNIFTY", -30)])]);
        let table = day.table();
        let confirmed = |from, to| Confirmed { client_id: 2, key: key(false, &future("NIFTY"), NRML), from, to };
        let line = table.check(What::Correct, &confirmed(0, 65)).unwrap();
        assert_eq!(line.order.unwrap().unwrap().units, 65);
        assert_eq!(table.check(What::Correct, &confirmed(-65, 65)).unwrap_err(), NotSent::Changed);
        assert_eq!(table.check(What::Close, &confirmed(65, 0)).unwrap_err(), NotSent::Nothing, "closed meanwhile");
        let gone = Confirmed { client_id: 9, ..confirmed(0, 65) };
        assert_eq!(table.check(What::Correct, &gone).unwrap_err(), NotSent::Nothing);
    }

    #[test]
    fn rule_19_while_paused_only_close_goes_out() {
        let mut day = Day::new(vec![client(2, &RIGHT, &[("NIFTY", 130), ("BANKNIFTY", -30)])]);
        day.door = Err(NotSent::Paused);
        let table = day.table();
        assert_eq!(refused(&table.lines(&all(What::Correct))[0]), NotSent::Paused);
        assert!(table.lines(&all(What::Close)).iter().all(|line| line.order.is_ok()));
        assert!(table.closed_at_limit(2).iter().all(|line| refused(line) == NotSent::Paused), "rule 33");
    }

    #[test]
    fn rule_27_a_limit_closes_what_the_app_opened_and_nothing_else() {
        let broker = [("NIFTY", 130), ("BANKNIFTY", -30), ("FINNIFTY", 60)];
        let day = Day::new(vec![ClientFacts { opens: Err(NotSent::OnlyClosing), ..client(3, &RIGHT, &broker) }]);
        let table = day.table();
        let lines = table.closed_at_limit(3);
        assert_eq!(moves(&lines), [(3, "BANKNIFTY".into(), -30, 0), (3, "NIFTY".into(), 65, 0)]);
        assert!(lines.iter().all(|line| line.order.is_ok()));
    }

    #[test]
    fn rule_26_a_client_at_its_limit_only_gets_smaller_positions() {
        let stopped =
            |has: &[(&str, i64)]| vec![ClientFacts { opens: Err(NotSent::OnlyClosing), ..client(3, &RIGHT, has) }];
        let more = Day::new(stopped(&[("BANKNIFTY", -30)]));
        assert_eq!(refused(&more.table().lines(&all(What::Correct))[0]), NotSent::OnlyClosing);
        let less = Day::new(stopped(&[("NIFTY", 130), ("BANKNIFTY", -30)]));
        assert!(less.table().lines(&all(What::Correct))[0].order.is_ok());
    }

    #[test]
    fn rule_11_the_clients_own_product_decides_when_intraday_is_over() {
        let mut as_mis = client(1, &RIGHT, &[]);
        as_mis.settings.other_product = Some(Product::Mis);
        let mut day = Day::new(vec![as_mis]);
        assert!(day.table().lines(&all(What::Correct))[0].order.is_ok());
        day.rules.intraday_stops.nse_fo = jiff::civil::time(10, 59, 0, 0);
        assert_eq!(refused(&day.table().lines(&all(What::Correct))[0]), NotSent::IntradayOver);
    }

    #[test]
    fn an_order_above_the_freeze_quantity_goes_in_several() {
        let day = Day::new(vec![client(1, &RIGHT, &[("NIFTY", -260), ("BANKNIFTY", -30)])]);
        let table = day.table();
        let lines = table.lines(&all(What::Correct));
        // 260 to close in two orders of at most 130, then 65 to open.
        assert_eq!((moves(&lines), lines[0].orders(&table.moment)), (vec![(1, "NIFTY".into(), -260, 65)], 3));
    }
}
