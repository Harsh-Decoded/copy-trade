//! Whole made-up market days, for the tests that play them in TEST and in LIVE: what the master does, drawn at random but
//! the same in every run, and what the pure rules (`domain::mirroring`) say that every client should have done.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use domain::mirroring::{
    ClientPosition, ClientSettings, Contract, MasterPosition, MasterTrade, MayTrade, Multiple, Product, Rounding,
    Segment, Side, Size,
};
use engine::accounts::forms::{ClientDraft, RoundingChoice, SizeKind};
use engine::clock::Clock;
use jiff::ToSpan;
use rust_decimal::Decimal;
use sqlx::Row;

use super::floor::{Floor, client, dec};

/// The strikes that are traded in these days.
pub const STRIKES: [i64; 3] = [26000, 26100, 26200];

/// One order as the database keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub client: String,
    pub strike: i64,
    pub units: i64,
    pub opens: bool,
}

/// Numbers that look random and are the same in every run.
pub struct Draw(pub u64);

impl Draw {
    pub fn below(&mut self, end: u64) -> u64 {
        // The constants of Knuth's MMIX generator; the high bits are the good ones.
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % end
    }
}

/// What the pure rules say about every client in every contract.
pub struct Book {
    pub clients: Vec<(&'static str, ClientSettings)>,
    contract: Contract,
    pub masters: BTreeMap<i64, MasterPosition>,
    pub positions: BTreeMap<(&'static str, i64), ClientPosition>,
    sent: Vec<Sent>,
    /// The order of the master that traded last.
    order: u32,
}

impl Book {
    /// What the master does next: one to three trades, often in one order, that open, add, close or turn.
    pub fn draw_trades(&mut self, draw: &mut Draw) -> Vec<(i64, i64, u32)> {
        let mut trades: Vec<(i64, i64, u32)> = Vec::new();
        for _ in 0..=draw.below(3) {
            let strike = STRIKES[draw.below(3) as usize];
            let net = self.masters.get(&strike).map_or(0, MasterPosition::net);
            let planned: i64 = trades.iter().filter(|(one, ..)| *one == strike).map(|(_, units, _)| units).sum();
            let net = net + planned;
            self.order += u32::from(draw.below(3) > 0);
            let units = match draw.below(6) {
                0 if net != 0 => -net,
                1 if net != 0 => -2 * net,
                2 => 65 * 30,
                3 => -65,
                4 => 65 * (1 + draw.below(8) as i64),
                _ => -65 * (1 + draw.below(8) as i64),
            };
            trades.push((strike, units, self.order));
        }
        trades
    }

    /// The master closes everything.
    pub fn closing_trades(&self) -> Vec<(i64, i64, u32)> {
        let net = |strike: &i64| Some((*strike, -self.masters.get(strike)?.net(), 9000));
        STRIKES.iter().filter_map(net).filter(|(_, units, _)| *units != 0).collect()
    }

    /// For [`four_clients`], in their order.
    pub fn of(settings: impl IntoIterator<Item = ClientSettings>) -> Self {
        let names = ["Anita Desai", "Kiran Rao", "Meera Joshi", "Sanjay Patel"];
        Self {
            clients: names.into_iter().zip(settings).collect(),
            contract: Contract::new(65, Decimal::new(5, 2), Some(1801)).unwrap(),
            masters: BTreeMap::new(),
            positions: BTreeMap::new(),
            sent: Vec::new(),
            order: 1000,
        }
    }

    pub fn follow(&mut self, trades: &[(i64, i64, u32)], may: MayTrade) {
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

    pub fn sent(&self) -> Vec<Sent> {
        let mut sent = self.sent.clone();
        // Kept in order for each client, as the database is asked.
        sent.sort_by(|one, other| one.client.cmp(&other.client));
        sent
    }

    pub fn held(&self) -> Vec<(String, i64, i64)> {
        let held = self.positions.iter().filter(|(_, position)| position.held != 0);
        held.map(|((client, strike), position)| ((*client).to_owned(), *strike, position.held)).collect()
    }
}

/// Four clients whose settings differ in everything that the rules look at.
pub fn four_clients(log_in: i64, master: i64) -> Vec<(ClientDraft, ClientSettings)> {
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

impl Floor {
    /// Several trades that the dealer software writes at once: (strike, units with a sign, master order).
    pub async fn trade_together(&mut self, trades: &[(i64, i64, u32)]) {
        self.app.clock.advance(Duration::from_secs(1));
        self.write_together(trades);
        self.until_read().await;
    }

    pub fn write_together(&mut self, trades: &[(i64, i64, u32)]) {
        let lines: Vec<String> = trades
            .iter()
            .map(|(strike, units, order)| {
                let line = self.line(*strike, *units);
                let own_order = format!(",,{},,,\r\n", self.trades);
                line.replace(&own_order, &format!(",,{order},,,\r\n"))
            })
            .collect();
        self.write(&lines.concat());
    }

    pub async fn sent(&self) -> Vec<Sent> {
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
    pub async fn cash(&self) -> BTreeMap<String, Decimal> {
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
    pub fn wait_minutes(&self, minutes: i64) {
        self.app.clock.advance_to(self.app.clock.now() + minutes.minutes());
    }
}
