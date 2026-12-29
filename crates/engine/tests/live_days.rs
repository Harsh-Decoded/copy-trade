//! Whole made-up market days in LIVE against the pretend XTS (brief of part 6): prices that move, answers that get lost,
//! orders that fill in parts, late or never, refusals and restarts. What the clients hold is compared with the pure rules
//! and with what the pretend broker counts.

#[path = "support/live.rs"]
mod live;
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use domain::mirroring::MayTrade;
use engine::platform::config::Mode;
use fake_xts::Filling;
use support::day::{Book, Draw, STRIKES, four_clients};
use support::floor::{Floor, nifty_call};

const READINGS: u32 = 9;

/// By client and strike, without the ones that hold nothing.
type Holdings = BTreeMap<(String, i64), i64>;

const ACCOUNTS: [(&str, &str); 4] =
    [("TC0101", "Anita Desai"), ("TC0102", "Kiran Rao"), ("TC0103", "Meera Joshi"), ("TC0104", "Sanjay Patel")];

impl Floor {
    async fn with_four_clients(seed: u64) -> (Self, Book, Draw) {
        let mut floor = Self::new(&[]).await;
        let master = floor.app.master_view(floor.asha).await.id;
        let clients = four_clients(floor.log_in, master);
        for (draft, _) in &clients {
            floor.save_client(draft).await;
        }
        floor.xts.move_prices_every(Duration::from_millis(200));
        floor.mirroring().switch_mode(floor.asha, Mode::Live, "LIVE").await.unwrap();
        floor.start().await;
        (floor, Book::of(clients.into_iter().map(|(_, settings)| settings)), Draw(seed))
    }

    /// What the broker counts from the orders of this app.
    fn at_the_broker(&self) -> Holdings {
        let mut holdings = Holdings::new();
        for order in self.xts.orders() {
            let client = ACCOUNTS.iter().find(|(account, _)| *account == order.account).unwrap().1;
            let strike = STRIKES.into_iter().find(|strike| nifty_call(*strike).number == order.number).unwrap();
            *holdings.entry((client.to_owned(), strike)).or_default() += order.filled;
        }
        holdings.retain(|_, units| *units != 0);
        holdings
    }

    /// What the app says that the clients have.
    async fn in_the_app(&self) -> Holdings {
        let has = self.positions().await.into_iter().filter(|one| one.filled != 0);
        has.map(|one| ((one.client, one.strike), one.filled)).collect()
    }

    /// Reads these trades, then waits until every order is over and the app counts what the broker counts. With `is_late`
    /// nothing fills for some seconds, so that orders get new prices.
    async fn play(&mut self, trades: &[(i64, i64, u32)], is_late: bool, what: &str) {
        self.wait_minutes(4);
        if is_late {
            self.xts.set_filling(Filling::Never);
        }
        self.trade_together_live(trades).await;
        if is_late {
            self.go_on_for(Duration::from_secs(2)).await;
            self.xts.set_filling(Filling::AtOnce);
            for order in self.xts.orders() {
                self.xts.fill_order(&order.id, order.units.abs());
            }
        }
        self.until(what, 1, async |floor| {
            floor.on_their_way().await.is_empty() && floor.in_the_app().await == floor.at_the_broker()
        })
        .await;
    }
}

/// Whatever goes wrong on the way, as long as every order can fill in the end, everybody holds what the rules say.
#[tokio::test]
async fn a_day_with_lost_answers_partial_fills_and_restarts_goes_as_the_rules_say() {
    let (mut floor, mut book, mut draw) = Floor::with_four_clients(4).await;
    for reading in 0..=READINGS {
        let trades = if reading == READINGS { book.closing_trades() } else { book.draw_trades(&mut draw) };
        // Each kind of trouble in turn.
        match reading % 5 {
            1 => floor.xts.lose_next_answer(),
            4 => {
                floor.restart().await;
                floor.start().await;
            }
            _ => {}
        }
        floor.xts.set_filling(if reading % 5 == 2 { Filling::Part(650) } else { Filling::AtOnce });
        floor.play(&trades, reading % 5 == 3, &format!("reading {reading}: {trades:?}")).await;
        book.follow(&trades, MayTrade::Yes);
        let wanted: Holdings = book.held().into_iter().map(|(client, strike, held)| ((client, strike), held)).collect();
        assert_eq!(floor.in_the_app().await, wanted, "reading {reading}: {trades:?}\n{:#?}", floor.titles().await);
    }
    assert_eq!(floor.at_the_broker(), Holdings::new(), "everybody is out");
    let orders = floor.xts.orders();
    // Nothing was bought or sold twice, however often it was sent.
    let filled: i64 = orders.iter().map(|order| order.filled.abs()).sum();
    assert_eq!(filled, book.sent().iter().map(|sent| sent.units.abs()).sum::<i64>());
    assert_eq!(orders.iter().map(|order| &order.tag).collect::<BTreeSet<_>>().len(), orders.len());
    floor.end_live().await;
}

/// Orders are refused and entries never fill. Nobody ever holds more than the rules say, or something on the other side,
/// and what stays open in the end is told.
#[tokio::test]
async fn a_day_with_refusals_never_leaves_a_client_with_more_than_the_rules_say() {
    let (mut floor, mut book, mut draw) = Floor::with_four_clients(5).await;
    for reading in 0..=READINGS {
        let trades = if reading == READINGS { book.closing_trades() } else { book.draw_trades(&mut draw) };
        floor.xts.set_filling(if draw.below(4) == 0 { Filling::Part(650) } else { Filling::AtOnce });
        for _ in 0..draw.below(3) {
            floor.xts.refuse_next_order(["RMS:Margin Exceeds", "Something nobody knows"][draw.below(2) as usize]);
        }
        floor.play(&trades, false, &format!("reading {reading}: {trades:?}")).await;
        book.follow(&trades, MayTrade::Yes);
        let wanted: Holdings = book.held().into_iter().map(|(client, strike, held)| ((client, strike), held)).collect();
        for one in floor.positions().await {
            let rule = wanted.get(&(one.client.clone(), one.strike)).copied().unwrap_or(0);
            let is_within = one.held == 0 || (one.held.signum() == rule.signum() && one.held.abs() <= rule.abs());
            assert!(is_within, "reading {reading}: {one:?}, the rules say {rule}: {trades:?}");
        }
    }
    let open = floor.in_the_app().await;
    assert!(!open.is_empty(), "this day leaves something open, or it shows nothing");
    let told = floor.open_problems().await;
    for (client, strike) in open.keys() {
        let is_told = told.iter().any(|one| {
            one.title.contains(&strike.to_string())
                && (one.title.contains(client.as_str())
                    || one.details.as_deref().is_some_and(|all| all.contains(client.as_str())))
        });
        assert!(is_told, "{client} still holds {strike}: {told:#?}");
    }
    floor.end_live().await;
}
