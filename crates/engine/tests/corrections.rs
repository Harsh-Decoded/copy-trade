//! The rules of part 7 with real pretend orders: differences made on purpose are found and corrected, positions are
//! closed, and the limits of the day stop a client. Against a real database, made-up trade files and a pretend XTS.

mod support;

use std::time::Duration;

use domain::rights::AccessRight;
use engine::clock::Clock;
use engine::corrections::Corrections;
use engine::corrections::table::{Ask, Confirmed, What};
use engine::corrections::view::{
    ClientPositions, LineView, Outcome, PositionRow, PositionsView, SentView, StandingView, WaitsView,
};
use engine::masters::MasterName;
use engine::mirroring::Run;
use engine::platform::config::Mode;
use engine::problem::Problem;
use engine::risk::LimitsDraft;
use engine::risk::view::{ClientRiskView, StateView};
use support::TestApp;
use support::floor::{Floor, KIRAN, MEERA, SANJAY, client, code, held, pause};

const CALL: i64 = 26_000;
/// With this last price somebody sells at 84.35, the price of the trade files. So a client buys at 84.35 whether the live
/// price was there in time or not, and the first price that the pretend XTS makes up is no loss.
const BOUGHT_AT: i64 = 8_430;

/// What a button asks for, of the clients of every master.
fn all(what: What) -> Ask {
    Ask { what, ..Ask::EVERYTHING }
}

fn confirmed(lines: &[LineView]) -> Vec<Confirmed> {
    let of =
        |line: &LineView| Confirmed { client_id: line.client_id, key: line.key.clone(), from: line.from, to: line.to };
    lines.iter().filter(|line| line.refused.is_none()).map(of).collect()
}

fn outcomes(sent: &[SentView]) -> Vec<Outcome> {
    sent.iter().map(|one| one.outcome).collect()
}

/// "Kiran Rao: 65 of 130, Missing { units: 65 }" for every row, the client's own positions included.
fn rows(view: &PositionsView) -> Vec<String> {
    let row = |client: &ClientPositions, row: &PositionRow| {
        let number = |units: Option<i64>| units.map_or_else(|| "?".to_owned(), |units| units.to_string());
        format!("{}: {} of {}, {:?}", client.name, number(row.has), number(row.should), row.standing)
    };
    view.clients.iter().flat_map(|client| client.rows.iter().map(move |one| row(client, one))).collect()
}

impl Floor {
    fn corrections(&self) -> &Corrections {
        self.app.engine.corrections()
    }

    async fn view(&self) -> PositionsView {
        self.corrections().overview(self.asha, None).await.unwrap()
    }

    async fn rows(&self) -> Vec<String> {
        rows(&self.view().await)
    }

    async fn preview(&self, ask: &Ask) -> Vec<LineView> {
        self.corrections().preview(self.asha, ask).await.unwrap().lines
    }

    /// Presses a button and confirms what it shows.
    async fn press(&self, ask: &Ask) -> Vec<Outcome> {
        let mut lines = self.preview(ask).await;
        // The first price of a contract comes some moments after its first trade.
        for _ in 0..200 {
            if !lines.iter().any(|line| line.refused.as_deref() == Some("There is no live price for it.")) {
                break;
            }
            pause().await;
            lines = self.preview(ask).await;
        }
        outcomes(&self.corrections().send(self.asha, ask.what, Mode::Test, confirmed(&lines)).await.unwrap())
    }

    /// The row of one client in a NIFTY call.
    async fn one(&self, name: &str, strike: i64) -> (i64, PositionRow) {
        let view = self.view().await;
        let client = view.clients.into_iter().find(|client| client.name == name).unwrap();
        let strike = format!(" {strike} CE");
        (client.id, client.rows.into_iter().find(|row| row.contract.ends_with(&strike)).unwrap())
    }

    async fn ask_one(&self, what: What, name: &str, strike: i64) -> Ask {
        self.until_priced(name, strike).await;
        let (client_id, row) = self.one(name, strike).await;
        Ask { client_id: Some(client_id), key: Some(row.key), ..all(what) }
    }

    async fn limits(&self, name: &str, loss: &str, profit: &str) {
        let risk = self.app.engine.risk();
        let now = self.risk(name).await;
        let draft = LimitsDraft {
            client_id: now.id,
            is_on: true,
            loss: loss.into(),
            profit: profit.into(),
            version: now.version,
        };
        risk.save_limits(self.asha, &draft).await.unwrap();
    }

    async fn risk(&self, name: &str) -> ClientRiskView {
        let clients = self.app.engine.risk().overview(self.asha).await.unwrap().clients;
        clients.into_iter().find(|client| client.name == name).unwrap()
    }

    /// Until the limits have stopped a client.
    async fn until_stopped(&self, name: &str) {
        for _ in 0..200 {
            if matches!(self.risk(name).await.state, StateView::OnlyClosing { .. }) {
                return;
            }
            pause().await;
        }
        panic!("{name} was not stopped: {:?}", self.risk(name).await);
    }

    /// Until there is a live price. The app asks XTS for new contracts, and for a new stream, some seconds apart.
    async fn until_priced(&self, name: &str, strike: i64) {
        for _ in 0..400 {
            if self.one(name, strike).await.1.last_price.is_some() {
                return;
            }
            self.app.clock.advance(Duration::from_secs(1));
            pause().await;
        }
        panic!("no price of {strike}");
    }

    async fn until_held(&self, wanted: &[support::floor::Held]) {
        for _ in 0..200 {
            if self.positions().await == wanted {
                return;
            }
            pause().await;
        }
        assert_eq!(self.positions().await, wanted);
    }
}

fn words(answer: Result<(), Problem>) -> String {
    answer.unwrap_err().detail
}

/// What the plan asks of this part.
#[tokio::test]
async fn differences_made_on_purpose_are_found_and_corrected() {
    let mut floor = Floor::running(&[KIRAN, MEERA, SANJAY]).await;
    floor.trade(CALL, 130).await;
    assert_eq!(
        floor.rows().await,
        ["Kiran Rao: 130 of 130, Matches", "Meera Joshi: 260 of 260, Matches", "Sanjay Patel: 65 of 65, Matches"]
    );
    assert!(floor.preview(&all(What::Correct)).await.is_empty(), "nothing to do");

    floor.resize("Kiran Rao", "2").await;
    floor.resize("Meera Joshi", "1").await;
    assert_eq!(
        floor.rows().await,
        [
            "Kiran Rao: 130 of 260, Missing { units: 130 }",
            "Meera Joshi: 260 of 130, TooMany { units: 130 }",
            "Sanjay Patel: 65 of 65, Matches"
        ]
    );
    let lines = floor.preview(&all(What::Correct)).await;
    let moves: Vec<_> = lines.iter().map(|line| (line.client.as_str(), line.from, line.to)).collect();
    assert_eq!(moves, [("Meera Joshi", 260, 130), ("Kiran Rao", 130, 260)], "what gets smaller goes first");
    let order = lines[0].order.as_ref().unwrap();
    assert_eq!((order.units, order.lots, order.orders), (130, 2, 1));

    assert_eq!(floor.press(&all(What::Correct)).await, [Outcome::Sent, Outcome::Sent]);
    let now = [held("Kiran Rao", CALL, 260), held("Meera Joshi", CALL, 130), held("Sanjay Patel", CALL, 65)];
    assert_eq!(floor.positions().await, now);
    assert!(floor.view().await.clients.iter().all(|one| one.rows[0].standing == StandingView::Matches));
    let records = floor.app.records().await;
    let [.., meera, kiran] = records.as_slice() else { panic!() };
    assert!(
        meera.starts_with("asha | ") && meera.ends_with("NIFTY 29 Dec 2026 26000 CE NRML from 260 to 130"),
        "{meera}"
    );
    assert!(kiran.contains("Kiran Rao (TC0101)") && kiran.ends_with("from 130 to 260"), "{kiran}");

    // All three follow the master as before.
    floor.trade(CALL, -65).await;
    let now = [held("Kiran Rao", CALL, 130), held("Meera Joshi", CALL, 65)];
    assert_eq!(floor.positions().await[..2], now);
    floor.end().await;
}

#[tokio::test]
async fn what_was_left_open_in_a_pause_is_found_and_corrected() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    floor.trade(CALL, 65).await;
    floor.mirroring().pause(floor.asha).await.unwrap();
    floor.trade(CALL, -65).await;
    let title = "2 clients still hold NIFTY 29 Dec 2026 26000 CE that the master has sold";
    floor.until_problems(&[title]).await;
    let left = ["Kiran Rao: 65 of 0, TooMany { units: 65 }", "Meera Joshi: 130 of 0, TooMany { units: 130 }"];
    assert_eq!(floor.rows().await, left);

    // Rule 19: Correct waits for Resume, and the restart keeps what was found.
    let lines = floor.preview(&all(What::Correct)).await;
    assert_eq!(
        lines[0].refused.as_deref(),
        Some("Mirroring is paused, so only Close sends an order. Press Resume first.")
    );
    floor.restart().await;
    assert_eq!(floor.rows().await, left);
    floor.start().await;
    let kiran = floor.ask_one(What::Correct, "Kiran Rao", CALL).await;
    assert_eq!(floor.press(&kiran).await, [Outcome::Sent]);
    floor.until_problems(&[title]).await;
    let meera = floor.ask_one(What::Correct, "Meera Joshi", CALL).await;
    assert_eq!(floor.press(&meera).await, [Outcome::Sent]);
    floor.until_problems(&[]).await;
    assert!(floor.positions().await.iter().all(|one| one.held == 0 && one.filled == 0 && !one.is_waiting));
    floor.trade(CALL, 65).await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", CALL, 65), held("Meera Joshi", CALL, 130)]);
    floor.end().await;
}

#[tokio::test]
async fn rule_14_a_closed_position_stays_closed_until_the_master_is_out_or_a_person_corrects_it() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    floor.trade(CALL, 65).await;
    for name in ["Kiran Rao", "Meera Joshi"] {
        let ask = floor.ask_one(What::Close, name, CALL).await;
        assert_eq!(floor.press(&ask).await, [Outcome::Sent]);
    }
    let waits = StandingView::Waits { why: WaitsView::ClosedByHand };
    assert_eq!(floor.one("Kiran Rao", CALL).await.1.standing, waits);
    floor.trade(CALL, 65).await;
    assert!(floor.positions().await.iter().all(|one| one.held == 0), "the master added, and both stay out");

    assert!(floor.preview(&all(What::Correct)).await.is_empty(), "to wait is no difference");
    let ask = floor.ask_one(What::Correct, "Meera Joshi", CALL).await;
    assert_eq!(floor.press(&ask).await, [Outcome::Sent]);
    assert_eq!(floor.one("Meera Joshi", CALL).await.1.has, Some(260));
    floor.trade(CALL, -130).await;
    floor.trade(CALL, 65).await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", CALL, 65), held("Meera Joshi", CALL, 130)]);
    floor.end().await;
}

#[tokio::test]
async fn rule_19_a_close_that_a_person_confirms_goes_out_while_mirroring_is_paused_and_stopped() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    floor.trade(CALL, 65).await;
    floor.trade(26_100, 65).await;
    floor.until_priced("Kiran Rao", 26_100).await;
    floor.mirroring().pause(floor.asha).await.unwrap();
    let kiran = floor.view().await.clients[0].id;
    let of_kiran = Ask { client_id: Some(kiran), ..all(What::Close) };
    assert_eq!(floor.press(&of_kiran).await, [Outcome::Sent; 2]);
    floor.mirroring().stop(floor.asha).await.unwrap();
    assert_eq!(floor.dashboard().await.run.run, Run::Stopped);
    assert_eq!(floor.press(&all(What::Close)).await, [Outcome::Sent; 2]);
    assert!(floor.positions().await.iter().all(|one| (one.held, one.filled) == (0, 0)));
    assert!(floor.preview(&all(What::Close)).await.is_empty());
    floor.end().await;
}

#[tokio::test]
async fn rule_10_what_changed_after_the_look_is_not_sent() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 65).await;
    let ask = floor.ask_one(What::Close, "Kiran Rao", CALL).await;
    let seen = confirmed(&floor.preview(&ask).await);
    floor.trade(CALL, 65).await;
    let sent = floor.corrections().send(floor.asha, What::Close, Mode::Test, seen).await.unwrap();
    assert_eq!(outcomes(&sent), [Outcome::Changed]);
    assert_eq!(floor.positions().await, [held("Kiran Rao", CALL, 130)]);
    let last = floor.app.last_record().await;
    assert!(last.contains("The quantity has changed"), "{last}");
    assert!(floor.open_problems().await.is_empty(), "nothing went wrong");
    // The same line twice in one press: the second is not sent again.
    let seen = confirmed(&floor.preview(&ask).await);
    let twice = [&seen[..], &seen[..]].concat();
    let sent = floor.corrections().send(floor.asha, What::Close, Mode::Test, twice).await.unwrap();
    assert_eq!(outcomes(&sent), [Outcome::Sent, Outcome::NotSent]);
    assert_eq!(floor.orders("").await.steps[0].results.len(), 1);
    floor.end().await;
}

#[tokio::test]
async fn rule_13_an_order_that_cannot_go_holds_up_no_other_and_becomes_a_problem() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 65).await;
    let ask = floor.ask_one(What::Close, "Kiran Rao", CALL).await;
    let mut seen = confirmed(&floor.preview(&ask).await);
    seen.push(Confirmed { client_id: 999, ..seen[0].clone() });
    floor.xts.set_away(true);
    floor.xts.drop_streams();
    for _ in 0..200 {
        if floor.one("Kiran Rao", CALL).await.1.last_price.is_none() {
            break;
        }
        pause().await;
    }
    let sent = floor.corrections().send(floor.asha, What::Close, Mode::Test, seen).await.unwrap();
    assert_eq!(outcomes(&sent), [Outcome::NotSent, Outcome::NotSent]);
    assert_eq!(sent[0].words.as_deref(), Some("There is no live price for it."));
    let problems = floor.open_problems().await;
    let of_close: Vec<_> = problems.iter().filter(|one| one.title.contains("was not closed")).collect();
    assert_eq!(of_close.len(), 1, "{problems:?}");
    assert_eq!(floor.positions().await, [held("Kiran Rao", CALL, 65)]);

    floor.xts.set_away(false);
    floor.until_priced("Kiran Rao", CALL).await;
    assert_eq!(floor.press(&ask).await, [Outcome::Sent]);
    let problems = floor.open_problems().await;
    assert!(!problems.iter().any(|one| one.title.contains("was not closed")), "it is solved: {problems:?}");
    floor.end().await;
}

#[tokio::test]
async fn rule_16_i_closed_this_myself_sends_nothing() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 65).await;
    let (id, row) = floor.one("Kiran Rao", CALL).await;
    let forget = |counted| floor.corrections().forget(floor.asha, id, &row.key, counted);
    assert_eq!(words(forget(130).await), "The quantity has changed. Look at the new one and confirm it.");
    forget(65).await.unwrap();
    assert_eq!(words(forget(65).await), "There is nothing to do any more.");
    let last = floor.app.records().await;
    assert!(last.iter().any(|one| one.ends_with("NRML 65, closed outside the app")), "{last:?}");
    let now = floor.one("Kiran Rao", CALL).await.1;
    assert_eq!(
        (now.has, now.counted, now.standing),
        (Some(0), 0, StandingView::Waits { why: WaitsView::ClosedByHand })
    );
    assert_eq!(floor.orders("").await.steps.len(), 1);
    // The next round of the master is mirrored again.
    floor.trade(CALL, -65).await;
    floor.trade(CALL, 65).await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", CALL, 65)]);
    floor.end().await;
}

#[tokio::test]
async fn rule_26_at_its_loss_limit_a_client_gets_no_new_trades_and_its_exits_are_still_mirrored() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    floor.price(CALL, BOUGHT_AT).await;
    floor.trade(CALL, 130).await;
    floor.limits("Kiran Rao", "1000", "").await;
    // 130 units, bought at the 84.35 of the trade file, that lose 6.50 each: 845 of 1,000.
    floor.price(CALL, 7_785).await;
    floor.until_problems(&["Kiran Rao came close to its loss limit of today"]).await;
    floor.price(CALL, 7_435).await;
    floor.until_stopped("Kiran Rao").await;
    let open = floor.until_problems(&["Kiran Rao reached its loss limit ₹1,000 with −₹1,300"]).await;
    assert_eq!(open[0].mark.light, engine::status::Light::Bad);
    assert_eq!(floor.positions().await[0], held("Kiran Rao", CALL, 130), "its position stays");

    floor.trade(26_100, 65).await;
    let kiran = &floor.newest().await[0];
    assert!(kiran.starts_with("Kiran Rao: Missed 65, "), "{kiran}");
    floor.trade(CALL, -65).await;
    assert_eq!(floor.positions().await[0], held("Kiran Rao", CALL, 65));
    // Nobody can bring it in by hand either; closing goes.
    let lines = floor.preview(&floor.ask_one(What::Correct, "Kiran Rao", 26_100).await).await;
    assert_eq!(
        lines[0].refused.as_deref(),
        Some("A limit stopped new trades for this client, so its positions can only get smaller.")
    );
    assert_eq!(floor.positions().await.iter().filter(|one| one.client == "Meera Joshi").count(), 2);

    // Rule 30: the stop stays for the day, also when the price comes back and after a restart. Rule 31: an admin allows
    // it again.
    floor.price(CALL, 12_000).await;
    floor.restart().await;
    assert!(matches!(floor.risk("Kiran Rao").await.state, StateView::OnlyClosing { .. }));
    floor.start().await;
    let id = floor.risk("Kiran Rao").await.id;
    floor.app.engine.risk().allow_again(floor.asha, id, Some("5000")).await.unwrap();
    floor.trade(26_200, 65).await;
    assert_eq!(floor.one("Kiran Rao", 26_200).await.1.has, Some(65));
    floor.end().await;
}

#[tokio::test]
async fn rule_27_the_setting_closes_what_the_app_opened_and_nothing_is_opened_again() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    let risk = floor.app.engine.risk();
    let version = risk.overview(floor.asha).await.unwrap().at_limit.version;
    risk.save_at_limit(floor.asha, true, version).await.unwrap();
    floor.trade(CALL, 65).await;
    floor.limits("Meera Joshi", "", "2000").await;
    floor.price(CALL, 12_000).await;
    floor.until_stopped("Meera Joshi").await;
    let closed = support::floor::Held { is_waiting: true, ..held("Meera Joshi", CALL, 0) };
    floor.until_held(&[held("Kiran Rao", CALL, 65), closed.clone()]).await;
    assert_eq!(floor.one("Meera Joshi", CALL).await.1.standing, StandingView::Waits { why: WaitsView::ClosedAtLimit });
    let last = floor.app.last_record().await;
    assert!(last.contains("Meera Joshi (TC0102)") && last.ends_with("from 130 to 0"), "{last}");
    floor.trade(CALL, 65).await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", CALL, 130), closed]);
    floor.end().await;
}

#[tokio::test]
async fn rule_33_while_paused_a_limit_warns_and_closes_only_after_resume() {
    let mut floor = Floor::running(&[KIRAN]).await;
    let risk = floor.app.engine.risk();
    let version = risk.overview(floor.asha).await.unwrap().at_limit.version;
    risk.save_at_limit(floor.asha, true, version).await.unwrap();
    floor.price(CALL, BOUGHT_AT).await;
    floor.trade(CALL, 65).await;
    floor.limits("Kiran Rao", "500", "").await;
    floor.mirroring().pause(floor.asha).await.unwrap();
    floor.price(CALL, 7_435).await;
    floor.until_stopped("Kiran Rao").await;
    // Rule 28: that it still holds it is a problem, once it lasts.
    for _ in 0..8 {
        floor.app.clock.advance(Duration::from_secs(1));
        tokio::time::sleep(Duration::from_millis(1100)).await;
    }
    let problems = floor.open_problems().await;
    let titles: Vec<&str> = problems.iter().map(|one| one.title.as_str()).collect();
    assert!(titles.contains(&"Kiran Rao reached a limit and still holds 65 NIFTY 29 Dec 2026 26000 CE"), "{titles:?}");
    assert_eq!(floor.positions().await, [held("Kiran Rao", CALL, 65)]);
    floor.mirroring().resume(floor.asha).await.unwrap();
    let closed = support::floor::Held { is_waiting: true, ..held("Kiran Rao", CALL, 0) };
    floor.until_held(&[closed]).await;
    floor.until_problems(&["Kiran Rao reached its loss limit ₹500 with −₹650"]).await;
    floor.end().await;
}

#[tokio::test]
async fn rule_10_a_trade_of_the_master_in_the_same_moment_leaves_no_client_behind() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 65).await;
    floor.until_priced("Kiran Rao", CALL).await;
    floor.trade(CALL, -65).await;
    for round in 0..8 {
        // The client waits, because the master bought in a pause.
        floor.mirroring().pause(floor.asha).await.unwrap();
        floor.trade(CALL, 65).await;
        floor.mirroring().resume(floor.asha).await.unwrap();
        let lines = confirmed(&floor.preview(&floor.ask_one(What::Correct, "Kiran Rao", CALL).await).await);
        assert_eq!((lines.len(), lines[0].from, lines[0].to), (1, 0, 65));
        floor.app.clock.advance(Duration::from_secs(1));
        let line = floor.line(CALL, -65);
        floor.write(&line);
        tokio::time::sleep(Duration::from_millis(round * 4)).await;
        floor.corrections().send(floor.asha, What::Correct, Mode::Test, lines).await.unwrap();
        floor.until_read().await;
        // Corrected before the master sold, it is sold with it; after that, nothing is bought any more.
        assert!(floor.positions().await.iter().all(|one| one.held == 0 && one.filled == 0), "round {round}");
    }
    floor.end().await;
}

#[tokio::test]
async fn a_close_that_the_end_of_the_app_cut_off_is_a_problem_until_it_is_pressed_again() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 65).await;
    let ask = floor.ask_one(What::Close, "Kiran Rao", CALL).await;
    assert_eq!(floor.press(&ask).await, [Outcome::Sent]);
    floor.app.engine.shutdown().await;
    let mut conn = floor.app.connection().await;
    // As if the PC lost its power between writing the order and sending it.
    for change in [
        "DELETE FROM order_fill WHERE order_id IN (SELECT order_id FROM client_order WHERE step_id IS NULL)",
        "UPDATE client_order SET state = 'waiting', ended_at = NULL, sent_at = NULL WHERE step_id IS NULL",
        "UPDATE client_position SET filled = 65, average = 84.35",
        "UPDATE mirror_state SET run = 'running', words = NULL",
    ] {
        sqlx::query(change).execute(&mut conn).await.unwrap();
    }
    floor.restart().await;
    let open = floor.until_problems(&["Kiran Rao did not sell 65 NIFTY 29 Dec 2026 26000 CE"]).await;
    assert_eq!(open[0].to_do, "Look at it on the Positions page and press Correct or Close there.");
    assert_eq!(floor.one("Kiran Rao", CALL).await.1.has, Some(65));
    let ask = floor.ask_one(What::Close, "Kiran Rao", CALL).await;
    assert_eq!(floor.press(&ask).await, [Outcome::Sent]);
    floor.until_problems(&[]).await;
    assert_eq!(floor.one("Kiran Rao", CALL).await.1.has, Some(0));
    floor.end().await;
}

#[tokio::test]
async fn rule_30_the_result_of_yesterday_stops_nobody_on_the_new_day() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 65).await;
    floor.price(CALL, 7_435).await;
    floor.trade(CALL, -65).await;
    floor.app.engine.shutdown().await;
    let tomorrow = floor.app.clock.now() + jiff::SignedDuration::from_hours(24);
    floor.app.clock.advance_to(tomorrow);
    floor.restart().await;
    // Lower than what was lost yesterday. The first looks come before mirroring has begun the day.
    floor.limits("Kiran Rao", "500", "").await;
    for _ in 0..3 {
        floor.app.clock.advance(Duration::from_secs(1));
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let state = floor.risk("Kiran Rao").await.state;
        assert!(!matches!(state, StateView::OnlyClosing { .. }), "{state:?}");
    }
    floor.end().await;
}

#[tokio::test]
async fn a_client_is_compared_with_its_own_master_only() {
    let mut floor = Floor::running(&[KIRAN]).await;
    let draft = MasterName { id: None, name: "Second".into(), version: None };
    let second = floor.app.engine.masters().save(floor.asha, &draft).await.unwrap();
    floor.save_client(&client(floor.log_in, second, "Meera Joshi", "TC0102", "2")).await;
    floor.trade(CALL, 65).await;
    let view = floor.view().await;
    assert_eq!(view.masters.iter().map(|one| one.name.as_str()).collect::<Vec<_>>(), ["Dealer", "Second"]);
    assert_eq!(rows(&view), ["Kiran Rao: 65 of 65, Matches"]);
    let other = floor.corrections().overview(floor.asha, Some(second)).await.unwrap();
    assert_eq!((other.master_id, other.rows.len(), rows(&other).len()), (Some(second), 0, 0));
    assert_eq!(other.clients[0].name, "Meera Joshi");
    // One contract for all clients is a matter of the shown master; "Close all positions" is one of every master.
    let of_second = Ask { master_id: Some(second), ..all(What::Close) };
    assert!(floor.preview(&of_second).await.is_empty());
    let everything = floor.preview(&Ask::EVERYTHING).await;
    assert_eq!(
        everything.iter().map(|line| (line.master_id, line.client.as_str())).collect::<Vec<_>>(),
        [(view.master_id.unwrap(), "Kiran Rao")]
    );
    assert!(other.is_any_open, "also on the page of a master whose clients hold nothing");
    floor.end().await;
}

#[tokio::test]
async fn the_page_is_for_everyone_and_its_buttons_for_daily_work() {
    let (app, asha) = TestApp::with_admin().await;
    let ravi = app.add(asha, "ravi", AccessRight::OnlyLook).await;
    let corrections = app.engine.corrections();
    let view = corrections.overview(ravi, None).await.unwrap();
    assert_eq!((view.master_id, view.clients.len()), (None, 0), "before the first master");
    assert_eq!(code(corrections.preview(ravi, &all(What::Close)).await), "access.not_allowed");
    assert_eq!(code(corrections.send(ravi, What::Close, Mode::Test, Vec::new()).await), "access.not_allowed");
    assert_eq!(code(corrections.forget(ravi, 1, "", 0).await), "access.not_allowed");
    let records = app.records().await;
    let [.., sent, forgot] = records.as_slice() else { panic!() };
    assert_eq!(sent, "ravi | Position not closed | The right “Only look” does not allow it");
    assert_eq!(forgot, "ravi | Mark as closed refused | The right “Only look” does not allow it");
    app.end().await;
}
