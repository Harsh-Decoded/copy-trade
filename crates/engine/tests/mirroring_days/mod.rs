//! Whole made-up market days played through the app: the trade file, the reading, the mirroring, the pretend orders and
//! the database, with a pretend XTS for prices and contracts.
//!
//! One day is told by hand, with numbers worked out on paper. The other days are drawn at random; there the pure rules
//! (`domain::mirroring`, compared with the Python program in their own tests) say what every client should have done.

use domain::mirroring::{MayTrade, WhyNot};

use super::support::day::{Book, Draw, four_clients};
use super::*;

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
    let mut book = Book::of(clients.into_iter().map(|(_, settings)| settings));
    let mut draw = Draw(seed);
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
        let trades = book.draw_trades(&mut draw);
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
    let last = book.closing_trades();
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
