//! Whole made-up market days played through the app: the trade file, the reading, the mirroring, the pretend orders and
//! the database, with a pretend XTS for prices and contracts.
//!
//! One day is told by hand, with numbers worked out on paper. The other days are drawn at random; there the pure rules
//! (`domain::mirroring`, compared with the Python program in their own tests) say what every client should have done.

use std::collections::BTreeSet;

use domain::mirroring::{
    ClientPosition, ClientSettings, Contract, MasterPosition, MasterTrade, MayTrade, Multiple, Product, Rounding,
    Segment, Side, Size, WhyNot,
};
use engine::accounts::forms::{RoundingChoice, SizeKind};
use sqlx::Row;

use super::support::floor::client;
use super::*;

/// The strikes that are traded in these days.
const STRIKES: [i64; 3] = [26000, 26100, 26200];

/// One order as the database keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    client: String,
    strike: i64,
    units: i64,
    opens: bool,
}

impl Floor {
    /// Several trades that the dealer software writes at once: (strike, units with a sign, master order).
    async fn trade_together(&mut self, trades: &[(i64, i64, u32)]) {
        self.app.clock.advance(Duration::from_secs(1));
        let lines: Vec<String> = trades
            .iter()
            .map(|(strike, units, order)| {
                let line = self.line(*strike, *units);
                let own_order = format!(",,{},,,\r\n", self.trades);
                line.replace(&own_order, &format!(",,{order},,,\r\n"))
            })
            .collect();
        self.write(&lines.concat());
        self.until_read().await;
    }

    async fn sent(&self) -> Vec<Sent> {
        let mut conn = self.app.connection().await;
        let rows = sqlx::query(
            "SELECT client_name, strike::bigint AS strike, units, opens FROM client_order ORDER BY client_name, order_id",
        )
        .fetch_all(&mut conn)
        .await
        .unwrap();
        let sent = rows.iter().map(|row| Sent {
            client: row.get("client_name"),
            strike: row.get("strike"),
            units: row.get("units"),
            opens: row.get("opens"),
        });
        sent.collect()
    }

    /// What each client paid and got, worked out from its fills alone.
    async fn cash(&self) -> BTreeMap<String, Decimal> {
        let mut conn = self.app.connection().await;
        let rows = sqlx::query(
            "SELECT client_name, -sum(order_fill.units * price) AS cash FROM order_fill \
             JOIN client_order USING (order_id) GROUP BY client_name",
        )
        .fetch_all(&mut conn)
        .await
        .unwrap();
        rows.iter().map(|row| (row.get("client_name"), row.get("cash"))).collect()
    }

    /// Later on the same day.
    fn wait_minutes(&self, minutes: i64) {
        self.app.clock.advance_to(self.app.clock.now() + minutes.minutes());
    }
}

/// A day that can be checked on paper. NIFTY has 65 units in a lot and the exchange takes at most 27 lots an order.
#[tokio::test]
async fn a_day_told_by_hand_gives_every_client_what_the_master_did_in_its_own_size() {
    let mut floor = Floor::new(&[KIRAN, MEERA, SANJAY]).await;
    // Held from before the start, so nobody follows it.
    floor.trade(26200, 65).await;
    floor.start().await;

    // The master buys four lots in two parts of one order.
    floor.trade_together(&[(26000, 130, 51), (26000, 130, 51)]).await;
    let all = |strike, kiran, meera, sanjay| {
        [held("Kiran Rao", strike, kiran), held("Meera Joshi", strike, meera), held("Sanjay Patel", strike, sanjay)]
    };
    let at = |positions: Vec<Held>, strike| -> Vec<Held> {
        positions.into_iter().filter(|one| one.strike == strike).collect()
    };
    assert_eq!(at(floor.positions().await, 26000), all(26000, 260, 520, 130));

    // Another client account of the dealer trades: none of our business.
    let other = bought(901, 26000, 6500, "OTHER1");
    floor.write(&other);

    // It sells more than it has: everyone closes first and then opens the other way.
    floor.wait_minutes(30);
    floor.trade(26000, -390).await;
    assert_eq!(at(floor.positions().await, 26000), all(26000, -130, -260, -65));
    let kiran: Vec<i64> =
        floor.sent().await.iter().filter(|sent| sent.client == "Kiran Rao").map(|sent| sent.units).collect();
    assert_eq!(kiran, [260, -260, -130]);

    // Forty lots at once: Meera's eighty go out as 27, 27 and 26.
    floor.wait_minutes(30);
    floor.trade(26100, 2600).await;
    assert_eq!(at(floor.positions().await, 26100), all(26100, 2600, 5200, 1300));
    let meera: Vec<i64> = floor
        .sent()
        .await
        .iter()
        .filter(|sent| sent.client == "Meera Joshi" && sent.strike == 26100)
        .map(|sent| sent.units)
        .collect();
    assert_eq!(meera, [1755, 1755, 1690]);

    // A pause over lunch. The master buys back half of its short and sells the forty lots.
    floor.wait_minutes(30);
    floor.mirroring().pause(floor.asha).await.unwrap();
    floor.trade(26000, 65).await;
    floor.trade(26100, -2600).await;
    floor.wait_minutes(15);
    floor.mirroring().resume(floor.asha).await.unwrap();
    let open = floor.open_problems().await;
    assert!(
        open.iter().any(|one| one.title.starts_with("3 clients still hold NIFTY 29 Dec 2026 26100 CE")),
        "{open:?}"
    );

    // The PC is restarted; what everyone holds is still there and nothing is sent twice.
    let before = (floor.positions().await, floor.sent().await);
    floor.restart().await;
    floor.start().await;
    assert_eq!((floor.positions().await, floor.sent().await), before);

    // The afternoon: the short is closed, and the contract from before the start is free once the master is flat.
    floor.wait_minutes(60);
    floor.trade(26000, 65).await;
    // A client whose result happens to be nothing at all has no line any more.
    assert!(at(floor.positions().await, 26000).iter().all(|one| (one.held, one.is_waiting) == (0, false)));
    floor.trade(26200, -65).await;
    floor.trade(26200, 130).await;
    assert_eq!(at(floor.positions().await, 26200), all(26200, 130, 260, 65));
    floor.trade(26200, -130).await;
    assert!(floor.positions().await.iter().all(|one| one.held == 0), "{:?}", floor.positions().await);
    floor.end().await;
}

/// Numbers that look random and are the same in every run.
struct Draw(u64);

impl Draw {
    fn below(&mut self, end: u64) -> u64 {
        // The constants of Knuth's MMIX generator; the high bits are the good ones.
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % end
    }
}

/// What the pure rules say about every client in every contract.
struct Book {
    clients: Vec<(&'static str, ClientSettings)>,
    contract: Contract,
    masters: BTreeMap<i64, MasterPosition>,
    positions: BTreeMap<(&'static str, i64), ClientPosition>,
    sent: Vec<Sent>,
}

impl Book {
    fn follow(&mut self, trades: &[(i64, i64, u32)], may: MayTrade) {
        for strike in STRIKES {
            let master = self.masters.entry(strike).or_default();
            let steps: Vec<_> = trades
                .iter()
                .filter(|trade| trade.0 == strike)
                .map(|(_, units, order)| {
                    let trade = MasterTrade { order: order.to_string(), side: Side::of(*units), units: units.abs() };
                    master.apply(&trade, Product::Nrml)
                })
                .collect();
            if steps.is_empty() {
                continue;
            }
            for (client, settings) in &self.clients {
                let known = self.positions.get(&(client, strike)).copied();
                let position = known.unwrap_or_else(|| ClientPosition::new_to(&steps));
                let followed = position.follow(&steps, Product::Nrml, settings, Some(&self.contract), may);
                let mut position = followed.position;
                for order in followed.orders.orders() {
                    position = position.count_order(order.units);
                    let (client, units, opens) = ((*client).to_owned(), order.units, order.opens);
                    self.sent.push(Sent { client, strike, units, opens });
                }
                self.positions.insert((client, strike), position);
            }
        }
    }

    fn sent(&self) -> Vec<Sent> {
        let mut sent = self.sent.clone();
        // Kept in order for each client, as the database is asked.
        sent.sort_by(|one, other| one.client.cmp(&other.client));
        sent
    }

    fn held(&self) -> Vec<(String, i64, i64)> {
        let held = self.positions.iter().filter(|(_, position)| position.held != 0);
        held.map(|((client, strike), position)| ((*client).to_owned(), *strike, position.held)).collect()
    }
}

/// Four clients whose settings differ in everything that the rules look at.
fn four_clients(log_in: i64, master: i64) -> Vec<(ClientDraft, ClientSettings)> {
    let plain = ClientSettings {
        is_on: true,
        size: Size::Multiple(Multiple::new(Decimal::ONE).unwrap()),
        rounding: Rounding::Down,
        at_least_one_lot: false,
        largest_position: None,
        largest_order: None,
        segments: BTreeSet::from([Segment::NseFo, Segment::BseFo]),
        products: BTreeSet::from([Product::Nrml, Product::Mis]),
        other_product: None,
    };
    let times = |text: &str| Size::Multiple(Multiple::new(dec(text)).unwrap());
    let draft = |name, account, size| client(log_in, master, name, account, size);
    vec![
        (
            ClientDraft {
                rounding: RoundingChoice::Nearest,
                largest_position: "1300".into(),
                ..draft("Anita Desai", "TC0101", "1.5")
            },
            ClientSettings {
                rounding: Rounding::Nearest,
                largest_position: Some(1300),
                size: times("1.5"),
                ..plain.clone()
            },
        ),
        (
            ClientDraft { size_kind: SizeKind::FixedLots, ..draft("Kiran Rao", "TC0102", "3") },
            ClientSettings { size: Size::fixed_lots(3).unwrap(), ..plain.clone() },
        ),
        (
            ClientDraft { largest_order: "650".into(), ..draft("Meera Joshi", "TC0103", "2") },
            ClientSettings { largest_order: Some(650), size: times("2"), ..plain.clone() },
        ),
        (
            ClientDraft { at_least_one_lot: true, ..draft("Sanjay Patel", "TC0104", "0.5") },
            ClientSettings { at_least_one_lot: true, size: times("0.5"), ..plain },
        ),
    ]
}

const READINGS: u32 = 60;

/// A day drawn at random: 60 readings of the trade file, with restarts between them.
struct RandomDay {
    seed: u64,
    has_pauses: bool,
}

async fn play(day: RandomDay) {
    let RandomDay { seed, has_pauses } = day;
    let mut floor = Floor::new(&[]).await;
    let master = floor.app.master_view(floor.asha).await.id;
    let clients = four_clients(floor.log_in, master);
    for (draft, _) in &clients {
        floor.save_client(draft).await;
    }
    floor.start().await;
    let names = ["Anita Desai", "Kiran Rao", "Meera Joshi", "Sanjay Patel"];
    let mut book = Book {
        clients: names.into_iter().zip(clients.into_iter().map(|(_, settings)| settings)).collect(),
        contract: Contract::new(65, Decimal::new(5, 2), Some(1801)).unwrap(),
        masters: BTreeMap::new(),
        positions: BTreeMap::new(),
        sent: Vec::new(),
    };
    let mut draw = Draw(seed);
    let mut order = 1000;
    let mut is_paused = false;
    for reading in 0..READINGS {
        // Past the minute in which opening orders are counted, so that the brake never holds.
        floor.wait_minutes(4);
        match draw.below(12) {
            0 | 1 if is_paused => {
                floor.mirroring().resume(floor.asha).await.unwrap();
                is_paused = false;
            }
            2 if has_pauses && !is_paused => {
                floor.mirroring().pause(floor.asha).await.unwrap();
                is_paused = true;
            }
            3 => {
                floor.restart().await;
                floor.start().await;
                is_paused = false;
            }
            _ => {}
        }
        floor.app.clock.advance(Duration::from_secs(1));
        let mut trades: Vec<(i64, i64, u32)> = Vec::new();
        for _ in 0..=draw.below(3) {
            let strike = STRIKES[draw.below(3) as usize];
            let net = book.masters.get(&strike).map_or(0, MasterPosition::net);
            let planned: i64 = trades.iter().filter(|(one, ..)| *one == strike).map(|(_, units, _)| units).sum();
            let net = net + planned;
            order += u32::from(draw.below(3) > 0);
            let units = match draw.below(6) {
                0 if net != 0 => -net,
                1 if net != 0 => -2 * net,
                2 => 65 * 30,
                3 => -65,
                4 => 65 * (1 + draw.below(8) as i64),
                _ => -65 * (1 + draw.below(8) as i64),
            };
            trades.push((strike, units, order));
        }
        floor.trade_together(&trades).await;
        book.follow(&trades, if is_paused { MayTrade::No(WhyNot::Paused) } else { MayTrade::Yes });
        let held = floor.positions().await.into_iter().filter(|one| one.held != 0);
        let mut held: Vec<_> = held.map(|one| (one.client, one.strike, one.held)).collect();
        held.sort();
        assert_eq!(held, book.held(), "seed {seed}, reading {reading}: {trades:?}");
    }

    // The end of the day: the master closes everything, and so does everyone else.
    if is_paused {
        floor.mirroring().resume(floor.asha).await.unwrap();
    }
    floor.wait_minutes(4);
    let last: Vec<_> = STRIKES
        .iter()
        .filter_map(|strike| Some((*strike, -book.masters.get(strike)?.net(), 9000)))
        .filter(|(_, units, _)| *units != 0)
        .collect();
    floor.trade_together(&last).await;
    book.follow(&last, MayTrade::Yes);
    let positions = floor.positions().await;
    assert!(positions.iter().all(|one| one.held == 0), "seed {seed}: {positions:?}");

    let sent = floor.sent().await;
    assert_eq!(sent, book.sent(), "seed {seed}");
    // What the master closed in a pause is still open at the client, until a person closes it (part 7).
    for one in &positions {
        let of_it = sent.iter().filter(|order| (&order.client, order.strike) == (&one.client, one.strike));
        assert_eq!(one.filled, of_it.map(|order| order.units).sum::<i64>(), "seed {seed}: {one:?}");
        assert!(has_pauses || one.filled == 0, "seed {seed}: {one:?}");
    }
    for one in &sent {
        assert_eq!(one.units % 65, 0, "whole lots: {one:?}");
        let most = if one.client == "Meera Joshi" { 650 } else { 1755 };
        assert!(one.units.abs() <= most, "too large: {one:?}");
    }
    assert!(sent.len() > 200, "seed {seed}: only {} orders", sent.len());
    // Everyone is flat, so the result of the day is the money that went in and out. This holds for a day without a pause,
    // because a pause leaves something open.
    if !has_pauses {
        let cash = floor.cash().await;
        for client in floor.dashboard().await.clients {
            assert_eq!(dec(&client.closed.replace(',', "")), cash[&client.name], "seed {seed}: {}", client.name);
        }
    }
    let day = floor.dashboard().await;
    assert_eq!(day.positions, positions.iter().filter(|one| one.filled != 0).count(), "seed {seed}");
    floor.end().await;
}

#[tokio::test]
async fn a_busy_day_goes_as_the_rules_say_and_its_result_is_the_money_of_its_fills() {
    play(RandomDay { seed: 1, has_pauses: false }).await;
}

#[tokio::test]
async fn a_busy_day_with_pauses_goes_as_the_rules_say() {
    play(RandomDay { seed: 2, has_pauses: true }).await;
}

#[tokio::test]
async fn another_busy_day_with_pauses_goes_as_the_rules_say() {
    play(RandomDay { seed: 3, has_pauses: true }).await;
}
