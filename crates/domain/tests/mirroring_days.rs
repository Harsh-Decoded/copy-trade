//! Whole runs of master trades played through the mirroring rules, with a broker that takes or refuses the orders:
//! the rules of the part 2 brief by name, the days recorded from the Python program, and random days.

use domain::mirroring::*;
use jiff::civil::time;
use proptest::prelude::*;
use rust_decimal::Decimal;

const LOT: i64 = 65;

fn nifty() -> Contract {
    Contract::new(LOT, Decimal::new(5, 2), Some(1801)).unwrap()
}

fn times(text: &str) -> Size {
    Size::Multiple(Multiple::new(text.parse().unwrap()).unwrap())
}

fn client(size: Size) -> ClientSettings {
    ClientSettings {
        is_on: true,
        size,
        rounding: Rounding::Down,
        at_least_one_lot: false,
        largest_position: None,
        largest_order: None,
        segments: Segment::ALL.into(),
        products: [Product::Nrml, Product::Mis, Product::Cnc].into(),
        other_product: None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Broker {
    Takes,
    Refuses,
}

/// The master, one client and what the client really holds at the broker.
#[derive(Debug)]
struct Day {
    client: ClientSettings,
    contract: Option<Contract>,
    product: Product,
    master: MasterPosition,
    position: Option<ClientPosition>,
    next_order: u32,
    at_broker: i64,
    sent: Vec<OrderSize>,
    missed: Vec<Missed>,
}

impl Day {
    fn new(client: ClientSettings) -> Self {
        Self {
            client,
            contract: Some(nifty()),
            product: Product::Nrml,
            master: MasterPosition::default(),
            position: None,
            next_order: 0,
            at_broker: 0,
            sent: Vec::new(),
            missed: Vec::new(),
        }
    }

    fn times(size: &str) -> Self {
        Self::new(client(times(size)))
    }

    /// Master trades that the app reads together: (units with a sign, master order).
    fn read(&mut self, trades: &[(i64, u32)], may: MayTrade, broker: Broker) {
        let steps: Vec<_> = trades
            .iter()
            .map(|(units, order)| {
                let trade = MasterTrade { order: order.to_string(), side: Side::of(*units), units: units.abs() };
                self.master.apply(&trade, self.product)
            })
            .collect();
        let before = self.position.unwrap_or_else(|| ClientPosition::new_to(&steps));
        let followed = before.follow(&steps, self.product, &self.client, self.contract.as_ref(), may);
        self.missed.extend(followed.missed);
        let mut position = followed.position;
        for order in followed.orders.orders() {
            position = position.count_order(order.units);
            self.sent.push(*order);
        }
        for order in followed.orders.orders() {
            if broker == Broker::Takes {
                self.at_broker += order.units;
            } else {
                let (after, missed) = position.order_did_not_happen(order.units);
                position = after;
                self.missed.extend(missed);
            }
        }
        self.position = Some(position);
    }

    fn master_trades(&mut self, units: i64) {
        self.master_trades_while(units, MayTrade::Yes, Broker::Takes);
    }

    fn master_trades_while(&mut self, units: i64, may: MayTrade, broker: Broker) {
        self.next_order += 1;
        self.read(&[(units, self.next_order)], may, broker);
    }

    fn held(&self) -> i64 {
        self.position.map_or(0, |position| position.held)
    }

    fn sent_units(&self) -> Vec<i64> {
        self.sent.iter().map(|order| order.units).collect()
    }
}

fn left_open(side: Side, units: i64) -> Missed {
    Missed { kind: MissedKind::LeftOpen, side, units }
}

const PAUSED: MayTrade = MayTrade::No(WhyNot::Paused);

#[test]
fn the_examples_of_the_brief() {
    let play = |client: ClientSettings, master: &[i64]| {
        let mut day = Day::new(client);
        master.iter().for_each(|units| day.master_trades(*units));
        day.sent_units()
    };
    assert_eq!(play(client(times("1.5")), &[130, -130]), [195, -195]);
    assert_eq!(play(client(times("1.5")), &[65]), [65]);
    assert_eq!(play(client(times("0.5")), &[65, 65]), [65]);
    assert_eq!(play(ClientSettings { at_least_one_lot: true, ..client(times("0.5")) }, &[65]), [65]);
    assert_eq!(play(client(times("1")), &[130, -195]), [130, -130, -65]);
    assert_eq!(play(client(Size::FixedLots(2)), &[325]), [130]);
    assert_eq!(play(ClientSettings { largest_position: Some(300), ..client(times("1")) }, &[650]), [260]);
    assert_eq!(play(client(times("1")), &[2600]), [1755, 845]);
}

#[test]
fn rule_3_fixed_lots_move_once_for_each_master_order() {
    let mut day = Day::new(client(Size::FixedLots(1)));
    day.read(&[(65, 1), (65, 1), (65, 2)], MayTrade::Yes, Broker::Takes);
    assert_eq!(day.at_broker, 130);
    day.read(&[(65, 2)], MayTrade::Yes, Broker::Takes);
    assert_eq!(day.at_broker, 130, "another piece of an order that was counted");
    day.read(&[(-65, 3)], MayTrade::Yes, Broker::Takes);
    day.read(&[(-65, 4)], MayTrade::Yes, Broker::Takes);
    assert_eq!((day.at_broker, day.master.net()), (0, 130), "the client can be out before the master is");
    day.read(&[(-130, 5)], MayTrade::Yes, Broker::Takes);
    day.read(&[(-65, 5)], MayTrade::Yes, Broker::Takes);
    assert_eq!(day.at_broker, -65, "the rest of the same order turns the master short");
}

#[test]
fn rule_4_a_flat_master_means_a_flat_client() {
    for size in [times("0.25"), times("2.75"), Size::FixedLots(3)] {
        let mut day = Day::new(client(size));
        for units in [650, -260, 1300, -1690] {
            day.master_trades(units);
        }
        assert_eq!((day.master.net(), day.at_broker, day.held()), (0, 0, 0));
    }
}

#[test]
fn rule_5_a_largest_order_splits_exits_too() {
    let mut day = Day::new(ClientSettings { largest_order: Some(150), ..client(times("1")) });
    day.master_trades(260);
    day.master_trades(-260);
    assert_eq!(day.sent_units(), [130, 130, -130, -130]);
}

#[test]
fn rule_6_a_new_size_counts_from_the_masters_next_trade() {
    let mut day = Day::times("1");
    day.master_trades(260);
    day.client.size = times("2");
    day.master_trades(-65);
    assert_eq!(day.held(), 260, "a larger size never adds while the master reduces");
    day.master_trades(65);
    assert_eq!(day.held(), 520);
    day.client.size = times("0.5");
    day.master_trades(-130);
    assert_eq!(day.held(), 65);
}

#[test]
fn rule_7_a_turn_closes_first_and_then_opens() {
    let mut day = Day::times("1");
    day.master_trades(65);
    day.master_trades(-130);
    let exit_then_entry = [OrderSize { units: -65, opens: false }, OrderSize { units: -65, opens: true }];
    assert_eq!(day.sent[1..], exit_then_entry);
}

#[test]
fn rule_10_delivery_never_goes_short() {
    let mut shares = client(times("1"));
    shares.other_product = Some(Product::Mis);
    for c in [client(times("1")), shares] {
        let mut day = Day::new(c);
        day.contract = Some(Contract::new(1, Decimal::new(5, 2), None).unwrap());
        day.product = Product::Cnc;
        day.master_trades(-10);
        assert_eq!(day.sent, []);
        day.master_trades(10);
        assert_eq!(day.sent_units(), [10]);
    }
    let mut own_delivery = Day::new(ClientSettings { other_product: Some(Product::Cnc), ..client(times("1")) });
    own_delivery.product = Product::Mis;
    own_delivery.master_trades(-65);
    assert_eq!(own_delivery.sent, []);
}

#[test]
fn rule_11_a_refused_entry_is_not_chased() {
    let mut day = Day::times("1");
    day.master_trades_while(65, MayTrade::Yes, Broker::Refuses);
    day.master_trades(65);
    day.master_trades(-130);
    assert_eq!((day.sent.len(), day.at_broker, day.missed.len()), (1, 0, 0));
    day.master_trades(65);
    assert_eq!(day.at_broker, 65, "after the master was flat the client joins again");
}

#[test]
fn rule_11_a_client_that_missed_a_part_gets_smaller_with_the_master() {
    let mut day = Day::times("1");
    day.master_trades(130);
    day.master_trades_while(130, PAUSED, Broker::Takes);
    assert_eq!(day.held(), 130);
    day.master_trades(-65);
    assert_eq!(day.held(), 130, "the master still holds more than the client");
    day.master_trades(-130);
    assert_eq!(day.held(), 65);
    day.master_trades(65);
    assert_eq!(day.held(), 65, "still waiting");
}

#[test]
fn rule_12_a_missed_exit_is_reported_once_and_never_closed_later() {
    let mut day = Day::times("1");
    day.master_trades(65);
    day.master_trades_while(-65, PAUSED, Broker::Takes);
    assert_eq!(day.missed, [left_open(Side::Sell, 65)]);
    day.master_trades(-65);
    assert_eq!((day.sent_units(), day.missed.len()), (vec![65, -65], 1), "the second order is the new short");

    let mut day = Day::times("1");
    day.master_trades(65);
    day.master_trades_while(-65, MayTrade::Yes, Broker::Refuses);
    assert_eq!((day.missed, day.position.unwrap().held), (vec![left_open(Side::Sell, 65)], 0));
}

#[test]
fn rule_12_after_a_part_was_refused_the_exit_is_only_what_the_client_really_has() {
    let mut day = Day::times("1");
    day.master_trades(130);
    let (position, missed) = day.position.unwrap().order_did_not_happen(65);
    day.position = Some(position);
    assert_eq!((position.held, missed), (65, None));
    day.master_trades(-130);
    assert_eq!(day.sent_units(), [130, -65]);
}

#[test]
fn rule_13_a_client_that_comes_late_waits_until_the_master_is_flat() {
    let mut day = Day::times("1");
    day.master.apply(&MasterTrade { order: "0".into(), side: Side::Buy, units: 65 }, Product::Nrml);
    day.master_trades(65);
    day.master_trades(-130);
    assert_eq!(day.sent, []);
    day.master_trades(65);
    assert_eq!(day.sent_units(), [65]);
}

#[test]
fn rule_19_without_a_contract_nothing_is_sized() {
    let mut day = Day::times("1");
    day.contract = None;
    let settings = day.client.clone();
    let may = settings.may_trade(Segment::NseFo, Product::Nrml, false, &IntradayStops::default(), time(10, 0, 0, 0));
    day.master_trades_while(65, may, Broker::Takes);
    day.master_trades(65);
    assert_eq!((day.sent.len(), day.held()), (0, 0), "also when the caller forgot to ask");
}

#[test]
fn when_only_closing_is_allowed_an_exit_goes_and_an_entry_is_reported() {
    let mut day = Day::times("1");
    day.master_trades(65);
    day.master_trades_while(-130, MayTrade::OnlyClose, Broker::Takes);
    assert_eq!((day.sent_units(), day.held()), (vec![65, -65], 0));
    assert_eq!(day.missed, [Missed { kind: MissedKind::Entry, side: Side::Sell, units: 65 }]);
}

#[test]
fn late_intraday_trades_are_left_to_the_broker_without_a_report() {
    let mut day = Day::times("1");
    day.master_trades(65);
    day.master_trades_while(-65, MayTrade::LeftToBroker, Broker::Takes);
    assert_eq!((day.held(), day.sent.len(), day.missed.len()), (65, 1, 0));
}

#[test]
fn an_entry_that_was_not_sent_in_time_is_given_up_but_an_exit_stays() {
    let entry = ClientPosition { held: 65, target: 130, is_waiting: false };
    let (after, missed) = entry.give_up_entry();
    assert_eq!(after, ClientPosition { held: 65, target: 65, is_waiting: true });
    assert_eq!(missed, Some(Missed { kind: MissedKind::Entry, side: Side::Buy, units: 65 }));
    let turn = ClientPosition { held: 65, target: -65, is_waiting: false };
    assert_eq!(turn.give_up_entry().0, ClientPosition { held: 65, target: 0, is_waiting: true });
    let exit = ClientPosition { held: 130, target: 65, is_waiting: false };
    assert_eq!(exit.give_up_entry(), (exit, None));
}

/// Days played through the Python program with made-up trades: the new rules give the same orders, reports and
/// positions. Set MIRRORING_DAYS to the path of a larger recording to compare that instead.
#[test]
fn the_python_program_gives_the_same_numbers() {
    let recorded = match std::env::var_os("MIRRORING_DAYS") {
        Some(path) => std::fs::read_to_string(path).unwrap(),
        None => include_str!("data/python_program_days.txt").to_owned(),
    };
    let mut day = Day::times("1");
    let mut compared = 0;
    for (number, line) in recorded.lines().enumerate() {
        if let Some(settings) = line.strip_prefix("client ") {
            day = recorded_client(settings);
            continue;
        }
        let (given, expected) = line.split_once(" => ").unwrap();
        assert_eq!(play_recorded(&mut day, given), expected, "line {}: {given} for {:?}", number + 1, day.client);
        compared += 1;
    }
    assert!(compared > 400, "only {compared} readings compared");
}

fn recorded_client(settings: &str) -> Day {
    let field: Vec<_> = settings.split(' ').collect();
    let size = if field[0] == "fixed" { Size::FixedLots(field[1].parse().unwrap()) } else { times(field[1]) };
    let limit = |text: &str| Some(text.parse().unwrap()).filter(|units| *units != 0);
    let mut day = Day::new(ClientSettings {
        rounding: if field[2] == "nearest" { Rounding::Nearest } else { Rounding::Down },
        at_least_one_lot: field[3] == "1",
        largest_position: limit(field[4]),
        largest_order: limit(field[5]),
        other_product: (field[8] == "CNC").then_some(Product::Cnc),
        ..client(size)
    });
    if field[6] == "cash" {
        day.contract = Some(Contract::new(1, Decimal::new(5, 2), None).unwrap());
    }
    day.product = match field[7] {
        "CNC" => Product::Cnc,
        "MIS" => Product::Mis,
        _ => Product::Nrml,
    };
    day
}

/// "BUY:65:1,SELL:65:2 0.5 paused taken" in, "orders reports held target" out, as the recording writes them.
fn play_recorded(day: &mut Day, given: &str) -> String {
    let field: Vec<_> = given.split(' ').collect();
    let trades: Vec<_> = field[0]
        .split(',')
        .map(|trade| {
            let part: Vec<_> = trade.split(':').collect();
            let side = if part[0] == "BUY" { Side::Buy } else { Side::Sell };
            (side.signed(part[1].parse().unwrap()), part[2].parse().unwrap())
        })
        .collect();
    if field[1] != "-" {
        day.client.size = times(field[1]);
    }
    let may = match field[2] {
        "yes" => MayTrade::Yes,
        "only_close" => MayTrade::OnlyClose,
        _ => PAUSED,
    };
    day.sent.clear();
    day.missed.clear();
    day.read(&trades, may, if field[3] == "refused" { Broker::Refuses } else { Broker::Takes });
    let list = |items: Vec<String>| if items.is_empty() { "-".to_owned() } else { items.join(",") };
    let orders = day.sent.iter().map(|o| format!("{}{}", o.units, if o.opens { 'o' } else { 'c' })).collect();
    let missed = day.missed.iter().map(|m| {
        let word = if m.kind == MissedKind::LeftOpen { "left" } else { "entry" };
        format!("{word}:{}", m.side.signed(m.units))
    });
    let position = day.position.unwrap();
    format!("{} {} {} {}", list(orders), list(missed.collect()), position.held, position.target)
}

fn any_client() -> impl Strategy<Value = ClientSettings> {
    let size = prop_oneof![
        (25i64..=500).prop_map(|hundredths| Size::Multiple(Multiple::new(Decimal::new(hundredths, 2)).unwrap())),
        (1u32..=5).prop_map(Size::FixedLots),
    ];
    let limit = || proptest::option::of(1i64..3000);
    (size, any::<bool>(), any::<bool>(), limit(), limit()).prop_map(
        |(size, nearest, at_least_one_lot, position, order)| ClientSettings {
            rounding: if nearest { Rounding::Nearest } else { Rounding::Down },
            at_least_one_lot,
            largest_position: position,
            largest_order: order,
            ..client(size)
        },
    )
}

fn any_may() -> impl Strategy<Value = MayTrade> {
    prop_oneof![8 => Just(MayTrade::Yes), 1 => Just(MayTrade::OnlyClose), 1 => Just(PAUSED)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    /// Whatever the master does and whatever goes wrong: whole lots only, below every limit, an exit never larger
    /// than what the client holds, and never on the other side of the master.
    #[test]
    fn on_any_day_orders_are_safe(
        settings in any_client(),
        readings in prop::collection::vec((prop::collection::vec((-60i64..=60, 1u32..12), 1..4), any_may(), any::<bool>()), 1..25),
    ) {
        let mut day = Day::new(settings);
        for (trades, may, refuses) in readings {
            let trades: Vec<_> = trades.into_iter().filter(|(lots, _)| *lots != 0).map(|(lots, order)| (lots * LOT, order)).collect();
            let before = day.held();
            day.sent.clear();
            day.read(&trades, may, if refuses { Broker::Refuses } else { Broker::Takes });
            let mut held = before;
            for order in &day.sent {
                prop_assert!(order_lots(order.units, &nifty()).is_ok() && order.units.abs() < 1801);
                if let Some(largest) = day.client.largest_order {
                    prop_assert!(order.units.abs() <= largest.max(LOT));
                }
                if order.opens {
                    prop_assert!(held * order.units >= 0, "an entry only adds");
                    prop_assert!(may == MayTrade::Yes);
                } else {
                    prop_assert!(held * order.units < 0 && order.units.abs() <= held.abs(), "an exit only closes");
                }
                held += order.units;
            }
            let (held, net) = (day.held(), day.master.net());
            prop_assert!(held.signum() == 0 || held.signum() == net.signum(), "held {held}, master {net}");
            if let Some(largest) = day.client.largest_position.filter(|_| !trades.is_empty()) {
                prop_assert!(held.abs() <= largest);
            }
        }
    }

    /// When every order went through, a flat master means a flat client, at the broker too.
    #[test]
    fn on_any_good_day_a_flat_master_means_a_flat_client(
        settings in any_client(),
        trades in prop::collection::vec((-60i64..=60, 1u32..12), 1..40),
    ) {
        let mut day = Day::new(settings);
        for (lots, order) in trades.into_iter().filter(|(lots, _)| *lots != 0) {
            day.read(&[(lots * LOT, order)], MayTrade::Yes, Broker::Takes);
            prop_assert_eq!(day.at_broker, day.held());
        }
        let net = day.master.net();
        if net != 0 {
            day.read(&[(-net, 99)], MayTrade::Yes, Broker::Takes);
        }
        prop_assert_eq!((day.at_broker, day.missed.len()), (0, 0));
    }
}
