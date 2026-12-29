//! LIVE orders against the pretend XTS (brief of part 6; the numbers in the names are its rules). Nothing here can reach a
//! real broker: a development build calls this computer only.

#[path = "support/live.rs"]
mod live;
mod support;

use std::time::Duration;

use engine::access::SessionId;
use engine::mirroring::Run;
use engine::platform::config::Mode;
use fake_xts::{Call, DEALER, Failure, Filling, OrderState, PretendOrder};
use support::floor::{Floor, KIRAN, MEERA, code, held, lines};

const CALL: i64 = 26_000;

#[tokio::test]
async fn rule_1_and_2_live_is_typed_only_while_stopped_and_starts_flat() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 130).await;
    let (mirroring, asha) = (floor.mirroring().clone(), floor.asha);
    assert_eq!(code(mirroring.switch_mode(asha, Mode::Live, "LIVE").await), "mirroring.runs");
    mirroring.stop(asha).await.unwrap();
    assert_eq!(code(mirroring.switch_mode(asha, Mode::Live, "live").await), "form.invalid");
    mirroring.switch_mode(asha, Mode::Live, " LIVE ").await.unwrap();
    let run = floor.run().await;
    assert_eq!((run.mode, run.run, run.by.as_deref()), (Mode::Live, Run::Stopped, Some("Asha Mehta")));
    assert_eq!(floor.positions().await, [], "the pretend position is not carried over");
    assert_eq!(code(mirroring.start(asha, Mode::Test).await), "mirroring.other_mode");

    // Rule 3: the mode stays after a restart, stopped.
    floor.restart().await;
    let run = floor.run().await;
    assert_eq!((run.mode, run.run), (Mode::Live, Run::Stopped));
    // The master holds the contract already, so the client only joins when it is flat again.
    floor.start().await;
    floor.trade_live(CALL, 65).await;
    floor.until("the step is written", 1, async |floor| !floor.orders("").await.steps.is_empty()).await;
    assert_eq!(
        lines(&floor.orders("").await.steps[0]),
        ["Kiran Rao: No order 0, The master already held it when this client joined"]
    );
    assert_eq!(floor.xts.orders(), []);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_5_to_8_the_first_order_is_one_lot_and_the_rest_follows_once_the_broker_is_seen_to_count_lots() {
    let mut floor = Floor::live(&[KIRAN, MEERA]).await;
    floor.trade_live(CALL, 130).await;
    floor.until_held(&[held("Kiran Rao", CALL, 130), held("Meera Joshi", CALL, 260)]).await;
    let mut orders = floor.at_broker();
    assert_eq!(orders.remove(0), "TC0101 65 of 65 Filled", "one lot alone first");
    orders.sort();
    assert_eq!(orders, ["TC0101 65 of 65 Filled", "TC0102 260 of 260 Filled"]);
    let tags: std::collections::BTreeSet<String> = floor.xts.orders().into_iter().map(|order| order.tag).collect();
    assert_eq!(tags.len(), 3, "every order has a tag of its own");

    // From now on whole orders go out.
    floor.trade_live(CALL, -130).await;
    floor.until_held(&[held("Kiran Rao", CALL, 0), held("Meera Joshi", CALL, 0)]).await;
    let mut sold = floor.at_broker().split_off(3);
    sold.sort();
    assert_eq!(sold, ["TC0101 -130 of -130 Filled", "TC0102 -260 of -260 Filled"]);
    assert_eq!(floor.newest().await, ["Kiran Rao: Filled 130", "Meera Joshi: Filled 260"]);
    assert_eq!(floor.titles().await, [""; 0]);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_8_a_broker_that_counts_units_makes_the_app_press_the_kill_switch() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.xts.count_units();
    floor.trade_live(CALL, 130).await;
    floor.until("the kill switch is on", 1, async |floor| floor.run().await.killed.is_some()).await;
    let run = floor.run().await;
    assert_eq!((run.run, run.by), (Run::Stopped, None), "the app stopped it itself");
    floor.until("nothing is on its way", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.at_broker(), ["TC0101 1 of 1 Filled"], "the rest never went out");
    let titles = floor.titles().await;
    assert!(titles.iter().any(|title| title.contains("the broker counts an order in another way")), "{titles:?}");
    let positions = floor.positions().await;
    assert_eq!((positions[0].held, positions[0].filled), (1, 1), "what the broker says is true");
    assert_eq!(code(floor.mirroring().start(floor.asha, Mode::Live).await), "mirroring.not_ready");
    floor.end_live().await;
}

#[tokio::test]
async fn rule_9_an_order_that_did_not_arrive_goes_again() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.xts.fail_next(Call::Place, Failure::TooSoon, 2);
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    assert_eq!(floor.at_broker(), ["TC0101 65 of 65 Filled"]);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_10_an_order_whose_answer_is_lost_is_found_in_the_order_book_and_not_sent_twice() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.xts.lose_next_answer();
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    assert_eq!(floor.at_broker(), ["TC0101 65 of 65 Filled"]);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_10_an_order_that_never_arrived_is_a_missed_entry_and_an_exit_is_left_open() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.xts.fail_next(Call::Place, Failure::Status(502), 1);
    floor.trade_live(CALL, 65).await;
    floor.until("the entry is given up", 5, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.newest().await, ["Kiran Rao: Not sent 65, It never arrived at the broker"]);
    assert_eq!(floor.titles().await, ["Kiran Rao did not get all of NIFTY 29 Dec 2026 26000 CE"]);

    floor.trade_live(CALL, -65).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    floor.xts.fail_next(Call::Place, Failure::Status(502), 1);
    floor.trade_live(CALL, -65).await;
    floor.until("the exit is given up", 5, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.newest().await, ["Kiran Rao: Left open 65, It never arrived at the broker"]);
    let positions = floor.positions().await;
    assert_eq!((positions[0].held, positions[0].filled), (0, 65), "a person has to close it");
    assert!(floor.titles().await.contains(&"Kiran Rao did not sell 65 NIFTY 29 Dec 2026 26000 CE".to_owned()));
    assert_eq!(floor.xts.orders().len(), 1, "it is never sent again by itself");
    floor.end_live().await;
}

#[tokio::test]
async fn rule_11_an_entry_is_cancelled_after_five_prices_and_an_exit_goes_on() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.xts.set_filling(Filling::Never);
    floor.trade_live(CALL, 65).await;
    floor.until("the entry is over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.at_broker(), ["TC0101 0 of 65 Cancelled"]);
    assert_eq!(floor.newest().await, ["Kiran Rao: Missed 65, Cancelled: not filled at any of its prices"]);
    floor.xts.set_filling(Filling::AtOnce);
    floor.trade_live(CALL, -65).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;

    // The price falls while the exit waits, so it gets new prices, and is told once.
    floor.xts.set_filling(Filling::AfterPriceChanges(7));
    floor.trade_live(CALL, -65).await;
    let mut paise = 8_000;
    for _ in 0..60 {
        paise -= 40;
        floor.price(CALL, paise).await;
        floor.app.clock.advance(Duration::from_millis(400));
        tokio::time::sleep(Duration::from_millis(250)).await;
        if floor.on_their_way().await.is_empty() {
            break;
        }
        if floor.on_their_way().await[0].price_changes >= 6 {
            let slow = "Kiran Rao: sell 65 NIFTY 29 Dec 2026 26000 CE is still not filled".to_owned();
            assert!(floor.titles().await.contains(&slow));
        }
    }
    floor.until_held(&[held("Kiran Rao", CALL, 0)]).await;
    let exit = floor.xts.orders().pop().unwrap();
    assert_eq!((exit.state, exit.prices.len()), (OrderState::Filled, 8));
    assert!(exit.prices.is_sorted_by(|a, b| a >= b), "{:?}", exit.prices);
    let titles = floor.titles().await;
    assert!(!titles.iter().any(|title| title.contains("still not filled")), "solved by itself: {titles:?}");
    floor.end_live().await;
}

#[tokio::test]
async fn rule_12_only_the_rest_of_a_partly_filled_order_goes_out_again() {
    let mut floor = Floor::live(&[KIRAN]).await;
    // So that the size of an order is proved.
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    floor.xts.set_filling(Filling::Part(65));
    floor.trade_live(CALL, 195).await;
    floor.until_held(&[held("Kiran Rao", CALL, 260)]).await;
    assert_eq!(
        floor.at_broker()[1..],
        ["TC0101 65 of 195 Cancelled", "TC0101 65 of 130 Cancelled", "TC0101 65 of 65 Filled"]
    );
    assert_eq!(floor.newest().await, ["Kiran Rao: Filled 195"]);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_13_the_client_closes_only_what_it_really_got() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.xts.set_filling(Filling::Never);
    floor.trade_live(CALL, 65).await;
    floor.until_at_broker(1).await;
    floor.trade_live(CALL, -65).await;
    floor.until("nothing is on its way", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.at_broker(), ["TC0101 0 of 65 Cancelled"], "nothing was bought, so nothing is sold");
    assert_eq!(floor.newest().await, ["Kiran Rao: Not needed 0"]);
    assert_eq!(floor.positions().await, []);
    assert_eq!(floor.titles().await, [""; 0]);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_14_and_15_after_a_refusal_the_client_gets_no_new_positions_until_it_is_allowed_again() {
    let mut floor = Floor::live(&[KIRAN, MEERA]).await;
    let (mirroring, asha) = (floor.mirroring().clone(), floor.asha);
    let mut rules = mirroring.rules(asha).await.unwrap().now;
    rules.after_refusal = "stop_client".into();
    mirroring.save_rules(asha, &rules).await.unwrap();
    floor.xts.refuse_next_order("RMS:Margin Exceeds, Required:125000.00, Available:5000.00");
    floor.trade_live(CALL, 65).await;
    floor.until("the orders are over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    let refused = "Not enough funds or margin. “RMS:Margin Exceeds, Required:125000.00, Available:5000.00”";
    assert_eq!(floor.newest().await, [format!("Kiran Rao: Refused 65, {refused}"), "Meera Joshi: Filled 130".into()]);
    let problems = floor.open_problems().await;
    let refused = problems.iter().find(|one| one.title.starts_with("Kiran Rao could not buy 65")).unwrap();
    assert_eq!(refused.to_do, "Add funds, or make the client's size smaller on Accounts.");
    assert!(problems.iter().any(|one| one.title == "No new positions for Kiran Rao"));
    let stop = floor.run().await.stops.remove(0);

    // Meera goes on; Kiran misses what opens, also after a restart.
    floor.restart().await;
    assert_eq!(floor.run().await.stops, std::slice::from_ref(&stop));
    floor.start().await;
    floor.trade_live(CALL, -65).await;
    floor.trade_live(CALL, 65).await;
    floor.until("the orders are over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    let newest = floor.newest().await;
    assert!(newest[0].starts_with("Kiran Rao: Missed 65, No new positions since"), "{newest:?}");
    assert_eq!(newest[1], "Meera Joshi: Filled 130");
    floor.mirroring().allow_again(floor.asha, stop.client_id).await.unwrap();
    assert_eq!(floor.run().await.stops, []);
    assert!(!floor.titles().await.iter().any(|title| title.starts_with("No new positions")));
    floor.trade_live(CALL, -65).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65), held("Meera Joshi", CALL, 130)]).await;
    floor.end_live().await;
}

#[tokio::test]
async fn rule_14_a_refused_exit_is_left_open_and_not_sent_again() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    floor.xts.fail_next(Call::Place, Failure::Refused("RMS:Blocked for trading"), 1);
    floor.trade_live(CALL, -65).await;
    floor.until("the exit is over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    let newest = floor.newest().await;
    assert_eq!(newest, ["Kiran Rao: Left open 65, The account may not trade this. “RMS:Blocked for trading”"]);
    let problem = floor.open_problems().await.remove(0);
    assert_eq!(problem.title, "Kiran Rao did not sell 65 NIFTY 29 Dec 2026 26000 CE");
    assert!(problem.to_do.ends_with("Press Correct on the Positions page, or close it in the trading software."));
    // The next trades of the master do not touch it.
    floor.trade_live(CALL, 65).await;
    floor.until("the entry is filled", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    let positions = floor.positions().await;
    assert_eq!((positions[0].held, positions[0].filled), (65, 130));
    floor.end_live().await;
}

#[tokio::test]
async fn rule_16_a_pause_takes_entries_out_of_the_market_and_leaves_exits_there() {
    let mut floor = Floor::live(&[KIRAN, MEERA]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65), held("Meera Joshi", CALL, 130)]).await;
    floor.xts.set_filling(Filling::Never);
    floor.trade_live(CALL, -65).await;
    floor.until_at_broker(4).await;
    let line = floor.line(26_100, 65);
    floor.write(&line);
    floor.until_at_broker(6).await;
    floor.mirroring().pause(floor.asha).await.unwrap();
    floor.until("only the exits are on their way", 1, async |floor| floor.on_their_way().await.len() == 2).await;
    let changes = floor.xts.orders()[2].prices.len();
    floor.app.clock.advance(Duration::from_secs(5));
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let states: Vec<OrderState> = floor.xts.orders()[2..].iter().map(|order| order.state).collect();
    assert_eq!(states, [OrderState::New, OrderState::New, OrderState::Cancelled, OrderState::Cancelled]);
    assert_eq!(floor.xts.orders()[2].prices.len(), changes, "no new price while paused");
    // They fill in the market, and that counts.
    for order in &floor.xts.orders()[2..4] {
        floor.xts.fill_order(&order.id, 1_000);
    }
    floor.until("the exits are over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    let left: Vec<i64> = floor.positions().await.iter().map(|one| one.filled).collect();
    assert_eq!(left, [0; 4]);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_18_a_cancelled_order_is_not_sent_again() {
    let mut floor = Floor::live(&[KIRAN, MEERA]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65), held("Meera Joshi", CALL, 130)]).await;
    floor.xts.set_filling(Filling::Never);
    floor.trade_live(CALL, -65).await;
    floor.until_at_broker(4).await;
    let exit = floor.on_their_way().await.remove(0);
    assert_eq!((exit.client.as_str(), exit.is_buy, exit.units, exit.opens), ("Kiran Rao", false, 65, false));
    let (mirroring, asha) = (floor.mirroring().clone(), floor.asha);
    mirroring.cancel(asha, exit.id).await.unwrap();
    floor.until("one is over", 1, async |floor| floor.on_their_way().await.len() == 1).await;
    mirroring.cancel_all(asha).await.unwrap();
    floor.until("all are over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(code(mirroring.cancel(asha, exit.id).await), "order.over");
    assert_eq!(
        floor.newest().await,
        ["Kiran Rao: Left open 65, Cancelled by hand", "Meera Joshi: Left open 130, Cancelled by hand"]
    );
    assert_eq!(floor.xts.orders().len(), 4);
    assert_eq!(floor.run().await.run, Run::Running, "mirroring goes on");
    floor.end_live().await;
}

#[tokio::test]
async fn rule_19_the_kill_switch_cancels_everything_and_stays_on_until_it_is_released() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.xts.set_filling(Filling::Never);
    floor.trade_live(CALL, 65).await;
    floor.until_at_broker(1).await;
    let vikram: SessionId = floor.app.add(floor.asha, "vikram", domain::rights::AccessRight::DailyWork).await;
    let (mirroring, asha) = (floor.mirroring().clone(), floor.asha);
    mirroring.kill(vikram).await.unwrap();
    floor.until("everything is cancelled", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.at_broker(), ["TC0101 0 of 65 Cancelled"]);
    assert_eq!(code(mirroring.release(vikram).await), "access.not_allowed");
    assert_eq!(code(mirroring.start(asha, Mode::Live).await), "mirroring.not_ready");
    floor.restart().await;
    let killed = floor.run().await.killed.unwrap();
    assert!(killed.words.starts_with("Pressed by"), "{killed:?}");
    floor.mirroring().release(floor.asha).await.unwrap();
    floor.xts.set_filling(Filling::AtOnce);
    floor.start().await;
    floor.trade_live(CALL, -65).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    floor.end_live().await;
}

#[tokio::test]
async fn rule_20_a_restart_counts_what_filled_meanwhile_and_cancels_entries() {
    let mut floor = Floor::live(&[KIRAN, MEERA]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65), held("Meera Joshi", CALL, 130)]).await;
    floor.xts.set_filling(Filling::Never);
    floor.trade_live(CALL, -65).await;
    floor.until_at_broker(4).await;
    floor.restart().await;
    let exits: Vec<PretendOrder> = floor.xts.orders().split_off(2);
    assert!(exits.iter().all(|order| order.state == OrderState::New), "exits stay in the market");
    floor.xts.fill_order(&exits[0].id, 1_000);
    floor.until("one is over", 1, async |floor| floor.on_their_way().await.len() == 1).await;
    let filled: Vec<i64> = floor.positions().await.iter().map(|one| one.filled).collect();
    assert_eq!(filled.iter().sum::<i64>(), if exits[0].account == "TC0101" { 130 } else { 65 });
    floor.xts.fill_order(&exits[1].id, 1_000);
    floor.until("all are over", 1, async |floor| floor.on_their_way().await.is_empty()).await;

    // An entry is taken out of the market before the app is gone.
    floor.start().await;
    floor.trade_live(CALL, 65).await;
    floor.until_at_broker(6).await;
    floor.restart().await;
    let entries: Vec<OrderState> = floor.xts.orders()[4..].iter().map(|order| order.state).collect();
    assert_eq!(entries, [OrderState::Cancelled, OrderState::Cancelled]);
    floor.until("nothing is on its way", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert!(floor.positions().await.iter().all(|one| one.filled == 0 && one.held == 0));
    floor.end_live().await;
}

#[tokio::test]
async fn rule_22_an_exit_waits_for_its_log_in_and_goes_when_it_is_back() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    let accounts = floor.app.engine.accounts().clone();
    accounts.log_out(floor.asha, floor.log_in).await.unwrap();
    floor.trade_live(CALL, -65).await;
    floor
        .until("it is told", 10, async |floor| {
            floor.titles().await.iter().any(|title| title.ends_with("still waits to go out"))
        })
        .await;
    assert_eq!(floor.xts.orders().len(), 1);
    accounts.log_in(floor.asha, floor.log_in).await.unwrap();
    floor.until_held(&[held("Kiran Rao", CALL, 0)]).await;
    assert!(floor.xts.has_session(&DEALER));
    floor.end_live().await;
}
