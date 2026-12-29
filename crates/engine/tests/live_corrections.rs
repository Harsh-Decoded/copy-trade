//! Correct, Close and closing at a limit with LIVE orders (brief of part 7; the numbers in the names are its rules), against
//! the pretend XTS. Nothing here can reach a real broker: a development build calls this computer only.

#[path = "support/live.rs"]
mod live;
mod support;

use std::time::Duration;

use engine::accounts::forms::ClientDraft;
use engine::corrections::Corrections;
use engine::corrections::table::{Ask, Confirmed, What};
use engine::corrections::view::{LineView, Outcome, PositionsView, StandingView, WaitsView};
use engine::platform::config::Mode;
use engine::risk::LimitsDraft;
use engine::risk::view::{ClientRiskView, StateView};
use fake_xts::{Call, Failure, Filling};
use support::floor::{Floor, KIRAN, MEERA, SANJAY, held, nifty_call};

const CALL: i64 = 26_000;
const OTHER: i64 = 26_100;
const SENT: (Outcome, Option<String>) = (Outcome::Sent, None);

/// Of the clients of every master.
fn all(what: What) -> Ask {
    Ask { what, ..Ask::EVERYTHING }
}

fn rows(page: &PositionsView) -> Vec<String> {
    let number = |units: Option<i64>| units.map_or_else(|| "?".to_owned(), |units| units.to_string());
    let of = |name: &str, row: &engine::corrections::view::PositionRow| {
        format!("{name}: {} of {}, {:?}", number(row.has), number(row.should), row.standing)
    };
    page.clients.iter().flat_map(|client| client.rows.iter().map(|row| of(&client.name, row))).collect()
}

impl Floor {
    fn corrections(&self) -> &Corrections {
        self.app.engine.corrections()
    }

    async fn page(&self) -> PositionsView {
        self.corrections().overview(self.asha, None).await.unwrap()
    }

    /// Until the broker was read after every fill and every contract has a price.
    async fn until_ready(&self) -> PositionsView {
        self.until("everybody is read and priced", 2, async |floor| {
            floor.on_their_way().await.is_empty()
                && floor.page().await.clients.iter().all(|client| {
                    let is_ready = |row: &engine::corrections::view::PositionRow| {
                        row.last_price.is_some() && row.standing != StandingView::OnItsWay
                    };
                    client.not_read.is_none() && client.rows.iter().all(is_ready)
                })
        })
        .await;
        self.page().await
    }

    /// The lines that a person sees, all of which can be confirmed.
    async fn seen(&self, ask: &Ask) -> Vec<Confirmed> {
        self.until_ready().await;
        let lines = self.corrections().preview(self.asha, ask).await.unwrap().lines;
        assert!(!lines.is_empty() && lines.iter().all(|line| line.refused.is_none()), "{lines:?}");
        let of = |line: &LineView| Confirmed {
            client_id: line.client_id,
            key: line.key.clone(),
            from: line.from,
            to: line.to,
        };
        lines.iter().map(of).collect()
    }

    /// Confirms what the page shows.
    async fn press(&self, ask: &Ask) -> Vec<(Outcome, Option<String>)> {
        let lines = self.seen(ask).await;
        self.confirm(ask.what, lines).await
    }

    /// A press, a moment after the last answer of the broker.
    async fn confirm(&self, what: What, lines: Vec<Confirmed>) -> Vec<(Outcome, Option<String>)> {
        self.app.clock.advance(Duration::from_secs(1));
        let sent = self.corrections().send(self.asha, what, Mode::Live, lines).await.unwrap();
        sent.into_iter().map(|one| (one.outcome, one.words)).collect()
    }

    /// One client, or one position of it.
    async fn ask_of(&self, what: What, name: &str, strike: Option<i64>) -> Ask {
        let client = self.page().await.clients.into_iter().find(|client| client.name == name).unwrap();
        let of_strike = |strike: i64| {
            let ends = format!(" {strike} CE");
            client.rows.iter().find(|row| row.contract.ends_with(&ends)).unwrap().key.clone()
        };
        Ask { client_id: Some(client.id), key: strike.map(of_strike), ..all(what) }
    }

    /// The client did something without the app: the broker holds `units` of a call for it.
    fn give(&self, account: &str, strike: i64, units: i64) {
        self.xts.set_position(account, nifty_call(strike).number, "NRML", units, 8_435);
    }

    async fn risk(&self, name: &str) -> ClientRiskView {
        let clients = self.app.engine.risk().overview(self.asha).await.unwrap().clients;
        clients.into_iter().find(|client| client.name == name).unwrap()
    }

    /// Stops a client at this loss and closes what the app opened for it.
    async fn close_at_a_loss_of(&self, name: &str, rupees: &str) {
        let risk = self.app.engine.risk();
        let version = risk.overview(self.asha).await.unwrap().at_limit.version;
        risk.save_at_limit(self.asha, true, version).await.unwrap();
        self.stop_at_a_loss_of(name, rupees).await;
    }

    async fn stop_at_a_loss_of(&self, name: &str, rupees: &str) {
        let risk = self.app.engine.risk();
        let ClientRiskView { id: client_id, version, .. } = self.risk(name).await;
        let draft = LimitsDraft { client_id, is_on: true, loss: rupees.into(), profit: String::new(), version };
        risk.save_limits(self.asha, &draft).await.unwrap();
    }

    async fn until_stopped(&self, name: &str) {
        self.until("the limit stops the client", 1, async |floor| {
            matches!(floor.risk(name).await.state, StateView::OnlyClosing { .. })
        })
        .await;
    }

    /// What the broker has of an account after the first `before` orders.
    fn since(&self, before: usize) -> Vec<String> {
        self.at_broker().split_off(before)
    }
}

// --- Correct and Close ----------------------------------------------------------------------------------------------

#[tokio::test]
async fn rules_9_and_12_correct_sends_a_real_order_for_every_difference() {
    let mut floor = Floor::live(&[KIRAN, MEERA, SANJAY]).await;
    floor.trade_live(CALL, 130).await;
    let now = [held("Kiran Rao", CALL, 130), held("Meera Joshi", CALL, 260), held("Sanjay Patel", CALL, 65)];
    floor.until_held(&now).await;
    let before = floor.xts.orders().len();
    // Differences made on purpose: two other sizes, and one client that traded over to the wrong side alone.
    floor.resize("Kiran Rao", "2").await;
    floor.resize("Meera Joshi", "1").await;
    floor.give("TC0103", CALL, -65);
    floor
        .until("the trade made alone is seen", 2, async |floor| floor.page().await.clients[2].rows[0].has == Some(-65))
        .await;
    let page = floor.until_ready().await;
    assert_eq!(
        rows(&page),
        [
            "Kiran Rao: 130 of 260, Missing { units: 130 }",
            "Meera Joshi: 260 of 130, TooMany { units: 130 }",
            "Sanjay Patel: -65 of 65, WrongSide { units: 130 }",
        ]
    );
    assert_eq!(floor.press(&all(What::Correct)).await, vec![SENT; 3]);
    let now = [held("Kiran Rao", CALL, 260), held("Meera Joshi", CALL, 130), held("Sanjay Patel", CALL, 65)];
    floor.until_held(&now).await;
    let mut sent = floor.since(before);
    assert_eq!(sent[0], "TC0102 -130 of -130 Filled", "what gets smaller goes first");
    sent.sort();
    assert_eq!(
        sent,
        ["TC0101 130 of 130 Filled", "TC0102 -130 of -130 Filled", "TC0103 65 of 65 Filled", "TC0103 65 of 65 Filled"],
        "over zero in two orders, one that closes and one that opens"
    );
    let page = floor.until_ready().await;
    let matches = |row: &engine::corrections::view::PositionRow| row.standing == StandingView::Matches;
    assert!(page.clients.iter().all(|client| client.rows.iter().all(matches)), "{:?}", rows(&page));
    assert_eq!(floor.titles().await, [""; 0]);

    // Everybody follows the master as before.
    floor.trade_live(CALL, -130).await;
    floor
        .until("everybody is out", 1, async |floor| {
            floor.on_their_way().await.is_empty() && floor.positions().await.iter().all(|one| one.filled == 0)
        })
        .await;
    floor.end_live().await;
}

#[tokio::test]
async fn rules_9_and_14_close_one_position_one_client_and_everything() {
    let mut floor = Floor::live(&[KIRAN, MEERA, SANJAY]).await;
    floor.trade_live(CALL, 130).await;
    floor.trade_live(OTHER, 130).await;
    floor
        .until("everybody is in", 1, async |floor| {
            floor.on_their_way().await.is_empty()
                && floor.positions().await.iter().map(|one| one.filled).sum::<i64>() == 910
        })
        .await;
    floor.until_ready().await;
    let before = floor.xts.orders().len();

    let one = floor.ask_of(What::Close, "Kiran Rao", Some(CALL)).await;
    assert_eq!(floor.press(&one).await, [SENT]);
    floor.until("it is closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(before), ["TC0101 -130 of -130 Filled"]);

    let meera = floor.ask_of(What::Close, "Meera Joshi", None).await;
    assert_eq!(floor.press(&meera).await, vec![SENT; 2]);
    floor.until("both are closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(before + 1), ["TC0102 -260 of -260 Filled"; 2]);

    assert_eq!(floor.press(&all(What::Close)).await, vec![SENT; 3]);
    floor.until("all are closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    let mut rest = floor.since(before + 3);
    rest.sort();
    assert_eq!(rest, ["TC0101 -130 of -130 Filled", "TC0103 -65 of -65 Filled", "TC0103 -65 of -65 Filled"]);
    assert!(floor.positions().await.iter().all(|one| one.held == 0 && one.filled == 0 && one.is_waiting));
    let page = floor.until_ready().await;
    let waits = StandingView::Waits { why: WaitsView::ClosedByHand };
    assert!(page.clients.iter().all(|client| client.rows.iter().all(|row| row.standing == waits)), "{:?}", rows(&page));

    // Rule 14: it stays closed while the master adds, and joins again once the master was out.
    floor.trade_live(CALL, 65).await;
    floor.go_on_for(Duration::from_secs(2)).await;
    assert_eq!(floor.xts.orders().len(), before + 6);
    floor.trade_live(CALL, -195).await;
    floor.trade_live(CALL, 65).await;
    floor
        .until("they joined again", 1, async |floor| {
            floor.on_their_way().await.is_empty() && floor.positions().await.iter().any(|one| one.filled == 65)
        })
        .await;
    floor.end_live().await;
}

#[tokio::test]
async fn rule_15_a_position_of_the_client_alone_is_closed_only_by_its_own_line() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    // More of the same contract, and one that the master never had.
    floor.give("TC0101", CALL, 195);
    floor.give("TC0101", OTHER, 130);
    floor
        .until("both are seen", 2, async |floor| {
            let has = |row: &engine::corrections::view::PositionRow| row.has.unwrap_or_default();
            floor.page().await.clients[0].rows.iter().map(has).sum::<i64>() == 325
        })
        .await;
    floor.until_ready().await;
    assert_eq!(floor.press(&all(What::Close)).await, [SENT], "only what is mirrored");
    floor.until("it is closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(1), ["TC0101 -195 of -195 Filled"], "all that the client has in it, as confirmed");
    floor.until_ready().await;
    let own = floor.ask_of(What::Close, "Kiran Rao", Some(OTHER)).await;
    assert_eq!(floor.press(&own).await, [SENT]);
    floor.until("it is closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(2), ["TC0101 -130 of -130 Filled"]);
    floor.end_live().await;
}

/// Rule 8 of part 6: nothing larger than one lot goes to a server that was not yet seen to count lots.
#[tokio::test]
async fn a_close_of_several_lots_proves_the_lots_of_a_new_log_in_first() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 195).await;
    floor.until_held(&[held("Kiran Rao", CALL, 195)]).await;
    let mut database = floor.app.connection().await;
    floor.app.engine.shutdown().await;
    sqlx::query("UPDATE xts_log_in SET counts_lots_since = NULL").execute(&mut database).await.unwrap();
    floor.restart().await;
    let before = floor.xts.orders().len();
    assert_eq!(
        floor.press(&all(What::Close)).await,
        [SENT],
        "stopped after the restart, and a Close goes all the same"
    );
    floor.until_held(&[held("Kiran Rao", CALL, 0)].map(|one| support::floor::Held { is_waiting: true, ..one })).await;
    assert_eq!(floor.since(before), ["TC0101 -65 of -65 Filled", "TC0101 -130 of -130 Filled"]);
    floor.end_live().await;
}

// --- Orders that do not go as wanted -----------------------------------------------------------------------------------

#[tokio::test]
async fn a_partly_filled_correct_and_close_send_only_the_rest_again() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 195).await;
    floor.until_held(&[held("Kiran Rao", CALL, 195)]).await;
    floor.give("TC0101", CALL, 0);
    floor.until("the difference is seen", 2, async |floor| floor.page().await.clients[0].rows[0].has == Some(0)).await;
    let before = floor.xts.orders().len();
    floor.xts.set_filling(Filling::Part(65));
    assert_eq!(floor.press(&all(What::Correct)).await, [SENT]);
    floor.until_held(&[held("Kiran Rao", CALL, 195)]).await;
    assert_eq!(
        floor.since(before),
        ["TC0101 65 of 195 Cancelled", "TC0101 65 of 130 Cancelled", "TC0101 65 of 65 Filled"]
    );
    // The rest of a Close goes on while mirroring is paused, as the Close itself does (rule 19).
    floor.mirroring().pause(floor.asha).await.unwrap();
    assert_eq!(floor.press(&all(What::Close)).await, [SENT]);
    floor.until("it is closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(
        floor.since(before + 3),
        ["TC0101 -65 of -195 Cancelled", "TC0101 -65 of -130 Cancelled", "TC0101 -65 of -65 Filled"]
    );
    assert_eq!(floor.positions().await[0].filled, 0);
    assert_eq!(floor.titles().await, [""; 0]);
    floor.end_live().await;
}

#[tokio::test]
async fn a_close_whose_answer_is_lost_is_found_and_not_sent_twice() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    let lines = floor.seen(&all(What::Close)).await;
    floor.xts.set_filling(Filling::Never);
    floor.xts.lose_next_answer();
    assert_eq!(floor.confirm(What::Close, lines.clone()).await, [SENT]);
    floor.until_at_broker(2).await;
    // Rule 11: whoever presses again meanwhile sends nothing.
    let words = "An order for it is still on its way. Wait for its result or cancel it first.";
    assert_eq!(floor.confirm(What::Close, lines).await, [(Outcome::NotSent, Some(words.to_owned()))]);
    let close = floor.xts.orders().pop().unwrap();
    floor.xts.fill_order(&close.id, 1_000);
    floor.until("it is closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(1), ["TC0101 -65 of -65 Filled"]);
    assert_eq!(floor.positions().await[0].filled, 0);
    floor.end_live().await;
}

#[tokio::test]
async fn a_close_that_never_arrived_or_is_refused_is_told_and_can_be_pressed_again() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    let lines = floor.seen(&all(What::Close)).await;
    floor.xts.fail_next(Call::Place, Failure::Status(502), 1);
    assert_eq!(floor.confirm(What::Close, lines).await, [SENT]);
    floor.until("it is given up", 5, async |floor| floor.on_their_way().await.is_empty()).await;
    let problem = floor.open_problems().await.remove(0);
    assert_eq!(problem.title, "Kiran Rao did not sell 65 NIFTY 29 Dec 2026 26000 CE");
    assert_eq!(problem.details.as_deref(), Some("It never arrived at the broker."));
    assert_eq!(floor.xts.orders().len(), 1);

    floor.xts.refuse_next_order("RMS:Blocked for trading");
    assert_eq!(floor.press(&all(What::Close)).await, [SENT]);
    floor.until("it is refused", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(1), ["TC0101 0 of -65 Rejected"]);
    floor.go_on_for(Duration::from_secs(3)).await;
    assert_eq!(floor.xts.orders().len(), 2, "never again by itself");
    let page = floor.until_ready().await;
    assert_eq!((page.clients[0].rows[0].has, floor.titles().await.len()), (Some(65), 1), "{:?}", floor.titles().await);

    assert_eq!(floor.press(&all(What::Close)).await, [SENT]);
    floor.until("it is closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(2), ["TC0101 -65 of -65 Filled"]);
    assert_eq!(floor.titles().await, [""; 0], "solved by itself");
    floor.end_live().await;
}

#[tokio::test]
async fn a_correct_that_nobody_fills_is_given_up_after_five_prices_and_shows_again() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    floor.resize("Kiran Rao", "2").await;
    floor.xts.set_filling(Filling::Never);
    assert_eq!(floor.press(&all(What::Correct)).await, [SENT]);
    floor.until("it is given up", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(1), ["TC0101 0 of 65 Cancelled"]);
    let title = "Kiran Rao did not get all of NIFTY 29 Dec 2026 26000 CE";
    assert_eq!(floor.titles().await, [title]);
    floor.xts.set_filling(Filling::AtOnce);
    let kiran = floor.ask_of(What::Correct, "Kiran Rao", Some(CALL)).await;
    assert_eq!(floor.press(&kiran).await, [SENT]);
    floor.until_held(&[held("Kiran Rao", CALL, 130)]).await;
    floor.end_live().await;
}

/// Rule 13: a line that fails holds up no other, and is told.
#[tokio::test]
async fn rule_13_a_refused_client_holds_up_nobody() {
    let mut floor = Floor::live(&[KIRAN, MEERA, SANJAY]).await;
    floor.trade_live(CALL, 130).await;
    let now = [held("Kiran Rao", CALL, 130), held("Meera Joshi", CALL, 260), held("Sanjay Patel", CALL, 65)];
    floor.until_held(&now).await;
    let before = floor.xts.orders().len();
    let lines = floor.seen(&all(What::Close)).await;
    // The broker says nothing about the first client that is read, and refuses the first order of the others.
    floor.xts.fail_next(Call::Positions, Failure::Refused("Account is blocked"), 1);
    floor.xts.fail_next(Call::Place, Failure::Refused("RMS:Blocked for trading"), 1);
    let answers = floor.confirm(What::Close, lines).await;
    let outcomes: Vec<Outcome> = answers.iter().map(|(outcome, _)| *outcome).collect();
    assert_eq!(outcomes.iter().filter(|outcome| **outcome == Outcome::Sent).count(), 2, "{answers:?}");
    floor.until("they are over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(before).len(), 1, "one refused, one filled");
    assert_eq!(floor.positions().await.iter().filter(|one| one.filled == 0).count(), 1);
    let titles = floor.titles().await;
    let told = |what: &str| titles.iter().filter(|title| title.contains(what)).count();
    assert_eq!((titles.len(), told("was not closed"), told("did not sell")), (2, 1, 1), "{titles:?}");
    floor.end_live().await;
}

// --- Pause, stop and kill switch -----------------------------------------------------------------------------------------

#[tokio::test]
async fn rule_19_with_the_kill_switch_on_only_a_close_by_hand_goes_out() {
    let mut floor = Floor::live(&[KIRAN, MEERA]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65), held("Meera Joshi", CALL, 130)]).await;
    // A Close that is in the market when the kill switch is pressed is cancelled like every order.
    floor.xts.set_filling(Filling::Never);
    let kiran = floor.ask_of(What::Close, "Kiran Rao", None).await;
    assert_eq!(floor.press(&kiran).await, [SENT]);
    floor.until_at_broker(3).await;
    floor.mirroring().kill(floor.asha).await.unwrap();
    floor.until("everything is cancelled", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(2), ["TC0101 0 of -65 Cancelled"]);
    floor.xts.set_filling(Filling::AtOnce);
    floor.go_on_for(Duration::from_secs(2)).await;
    assert_eq!(floor.xts.orders().len(), 3, "it does not come back by itself");

    floor.resize("Meera Joshi", "3").await;
    floor.until_ready().await;
    let meera = floor.ask_of(What::Correct, "Meera Joshi", None).await;
    let line = floor.corrections().preview(floor.asha, &meera).await.unwrap().lines.remove(0);
    assert_eq!(line.refused.as_deref(), Some("The kill switch is on, so only Close sends an order."));
    assert_eq!(floor.press(&all(What::Close)).await, vec![SENT; 2]);
    floor.until("both are closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    let mut sent = floor.since(3);
    sent.sort();
    assert_eq!(sent, ["TC0101 -65 of -65 Filled", "TC0102 -130 of -130 Filled"]);
    floor.end_live().await;
}

/// The app ends between the press and the order: what was only written is not sent after the restart (rule 20 of part 6).
#[tokio::test]
async fn a_close_that_was_not_sent_when_the_app_ended_is_told_and_not_sent_later() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    let lines = floor.seen(&all(What::Close)).await;
    floor.xts.fail_next(Call::Place, Failure::TooSoon, 3);
    assert_eq!(floor.confirm(What::Close, lines).await, [SENT]);
    floor.restart().await;
    floor.until("it is given up", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    floor.go_on_for(Duration::from_secs(2)).await;
    assert_eq!(floor.xts.orders().len(), 1);
    let positions = floor.positions().await;
    assert_eq!((positions[0].held, positions[0].filled), (0, 65));
    assert_eq!(floor.titles().await, ["Kiran Rao did not sell 65 NIFTY 29 Dec 2026 26000 CE"]);
    // Stopped after the restart, and a person can close it all the same.
    assert_eq!(floor.press(&all(What::Close)).await, [SENT]);
    floor.until("it is closed", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.since(1), ["TC0101 -65 of -65 Filled"]);
    floor.end_live().await;
}

#[tokio::test]
async fn a_close_in_the_market_when_the_app_ends_is_followed_after_the_restart() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    floor.xts.set_filling(Filling::Never);
    assert_eq!(floor.press(&all(What::Close)).await, [SENT]);
    floor.until_at_broker(2).await;
    floor.restart().await;
    let close = floor.xts.orders().pop().unwrap();
    floor.xts.fill_order(&close.id, 1_000);
    floor.until("it is over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    assert_eq!(floor.at_broker().len(), 2);
    let positions = floor.positions().await;
    assert_eq!((positions[0].held, positions[0].filled, positions[0].is_waiting), (0, 0, true));
    assert_eq!(floor.titles().await, [""; 0]);
    floor.end_live().await;
}

/// Rule 14 of part 6 beside Correct: the person reads why nothing opens, not that something has changed.
#[tokio::test]
async fn rule_11_correct_opens_nothing_for_a_client_that_a_refused_order_stopped() {
    let mut floor = Floor::live(&[KIRAN]).await;
    let mut rules = floor.mirroring().rules(floor.asha).await.unwrap().now;
    rules.after_refusal = "stop_client".into();
    floor.mirroring().save_rules(floor.asha, &rules).await.unwrap();
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    floor.xts.refuse_next_order("RMS:Margin Exceeds, Required:125000.00, Available:5000.00");
    floor.trade_live(OTHER, 65).await;
    floor.until("it is refused", 1, async |floor| !floor.run().await.stops.is_empty()).await;
    floor.resize("Kiran Rao", "2").await;
    floor.until_ready().await;
    let ask = floor.ask_of(What::Correct, "Kiran Rao", Some(CALL)).await;
    let line = floor.corrections().preview(floor.asha, &ask).await.unwrap().lines.remove(0);
    let why = "The client gets no new positions since an order was refused. Press Allow again on the Dashboard first.";
    assert_eq!(line.refused.as_deref(), Some(why));
    let lines = vec![Confirmed { client_id: line.client_id, key: line.key, from: line.from, to: line.to }];
    assert_eq!(floor.confirm(What::Correct, lines).await, [(Outcome::NotSent, Some(why.to_owned()))]);
    floor.mirroring().allow_again(floor.asha, Some(line.client_id)).await.unwrap();
    assert_eq!(floor.press(&ask).await, [SENT]);
    floor.until("it is there", 1, async |floor| floor.positions().await[0].filled == 130).await;
    floor.end_live().await;
}

// --- Closing at a limit ------------------------------------------------------------------------------------------------

#[tokio::test]
async fn rules_26_and_27_at_the_limit_the_app_closes_what_it_opened_and_nothing_else() {
    let mut floor = Floor::live(&[KIRAN, MEERA]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65), held("Meera Joshi", CALL, 130)]).await;
    // Kiran has a call of its own, and one lot more of the mirrored one.
    floor.give("TC0101", CALL, 130);
    floor.give("TC0101", OTHER, 65);
    floor.close_at_a_loss_of("Kiran Rao", "3000").await;
    floor.until_ready().await;
    floor.price(CALL, 6_035).await;
    floor.until_stopped("Kiran Rao").await;
    floor.until("it is closed", 1, async |floor| floor.xts.orders().len() == 3).await;
    floor.until("it is over", 1, async |floor| floor.on_their_way().await.is_empty()).await;
    floor.go_on_for(Duration::from_secs(4)).await;
    assert_eq!(floor.since(2), ["TC0101 -65 of -65 Filled"], "once, and only the app's own");
    let page = floor.until_ready().await;
    let kiran: Vec<_> = page.clients[0].rows.iter().map(|row| row.has).collect();
    assert_eq!(kiran, [Some(65), Some(65)]);
    let titles = floor.titles().await;
    assert!(titles.len() == 1 && titles[0].starts_with("Kiran Rao reached its loss limit ₹3,000"), "{titles:?}");
    let positions = floor.positions().await;
    assert_eq!((positions[0].filled, positions[1].filled), (0, 130), "nobody else is touched");
    // The master goes on; the client stays out, also with something new.
    floor.trade_live(CALL, 65).await;
    floor.until("Meera follows", 1, async |floor| floor.positions().await[1].filled == 260).await;
    floor.trade_live(26_200, 65).await;
    floor.until("Meera follows", 1, async |floor| floor.xts.orders().len() == 5).await;
    assert!(floor.since(3).iter().all(|line| line.starts_with("TC0102")), "{:?}", floor.at_broker());
    floor.end_live().await;
}

/// Kiran holds so many units of the call, and the app closes them at a loss of ₹1,500, which `AT_THE_LIMIT` makes.
async fn kiran_with(units: i64) -> Floor {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, units).await;
    floor.until_held(&[held("Kiran Rao", CALL, units)]).await;
    floor.close_at_a_loss_of("Kiran Rao", "1500").await;
    floor.until_ready().await;
    floor
}

/// In paise.
const AT_THE_LIMIT: i64 = 6_035;
const NOT_SOLD: &str = "Kiran Rao did not sell 65 NIFTY 29 Dec 2026 26000 CE";
const STILL_HOLDS: &str = "Kiran Rao reached a limit and still holds 65 NIFTY 29 Dec 2026 26000 CE";

impl Floor {
    /// The problems beside the limit itself, with what to do about them.
    async fn beside_the_limit(&self) -> Vec<(String, String)> {
        let problems = self.open_problems().await.into_iter().map(|problem| (problem.title, problem.to_do));
        let (limit, others): (Vec<_>, Vec<_>) =
            problems.partition(|(title, _)| title.contains("reached its loss limit"));
        assert_eq!(limit.len(), 1, "{limit:?} {others:?}");
        others
    }

    async fn until_over(&self) {
        self.until("every order is over", 5, async |floor| floor.on_their_way().await.is_empty()).await;
    }
}

/// Rule 28 and decision 0074; rule 14 of part 6: what the broker refused is not sent again by itself.
#[tokio::test]
async fn rule_28_a_refused_close_at_a_limit_waits_for_a_person() {
    let floor = kiran_with(65).await;
    floor.xts.refuse_next_order("RMS:Blocked for trading");
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until_at_broker(2).await;
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(8)).await;
    assert_eq!(floor.since(1), ["TC0101 0 of -65 Rejected"], "one order, not one every second");
    let told = floor.beside_the_limit().await;
    assert_eq!((told.len(), told[0].0.as_str()), (1, NOT_SOLD));
    assert!(told[0].1.ends_with("The app does not send it again. Press Close on the Positions page."), "{told:?}");

    // In a pause nobody reads that the app goes on trying.
    floor.mirroring().pause(floor.asha).await.unwrap();
    floor.go_on_for(Duration::from_secs(8)).await;
    assert_eq!(floor.beside_the_limit().await, told);
    floor.mirroring().resume(floor.asha).await.unwrap();

    // The Close of the person goes wrong too: the app does not take it over again.
    floor.xts.refuse_next_order("RMS:Blocked for trading");
    assert_eq!(floor.press(&all(What::Close)).await, [SENT]);
    floor.until_at_broker(3).await;
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(4)).await;
    assert_eq!(floor.xts.orders().len(), 3);
    assert_eq!(floor.press(&all(What::Close)).await, [SENT]);
    floor.until_over().await;
    assert_eq!(floor.since(3), ["TC0101 -65 of -65 Filled"]);
    assert_eq!(floor.beside_the_limit().await, []);
    floor.end_live().await;
}

/// Correct sends nothing when only the count is wrong (rule 17), and the position still has to be closed.
#[tokio::test]
async fn rule_28_a_count_that_is_set_right_does_not_hide_an_open_position() {
    let floor = kiran_with(65).await;
    floor.xts.refuse_next_order("RMS:Blocked for trading");
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until_at_broker(2).await;
    floor.until_over().await;
    assert_eq!(floor.press(&all(What::Correct)).await, [(Outcome::CountSet, None)]);
    assert_eq!(floor.positions().await[0].filled, 65);
    floor.go_on_for(Duration::from_secs(8)).await;
    assert_eq!(floor.xts.orders().len(), 2);
    let to_do = "Press Close on the Positions page.";
    assert_eq!(floor.beside_the_limit().await, [(STILL_HOLDS.to_owned(), to_do.to_owned())]);
    assert_eq!(floor.press(&all(What::Close)).await, [SENT]);
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(2)).await;
    assert_eq!(floor.since(2), ["TC0101 -65 of -65 Filled"]);
    assert_eq!(floor.beside_the_limit().await, []);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_28_a_refused_part_of_a_large_close_is_not_sent_again() {
    let floor = kiran_with(130).await;
    let accounts = floor.app.engine.accounts();
    let kiran = accounts.overview(floor.asha).await.unwrap().clients.remove(0).draft;
    accounts.save_client(floor.asha, &ClientDraft { largest_order: "65".into(), ..kiran }).await.unwrap();
    let before = floor.xts.orders().len();
    floor.xts.refuse_next_order("RMS:Blocked for trading");
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until_at_broker(before + 2).await;
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(5)).await;
    assert_eq!(floor.since(before), ["TC0101 0 of -65 Rejected", "TC0101 -65 of -65 Filled"]);
    assert_eq!(floor.beside_the_limit().await[0].0, NOT_SOLD);
    floor.end_live().await;
}

/// Rule 10 of part 6: it can still come, so another one could close the position twice.
#[tokio::test]
async fn rule_28_a_close_at_a_limit_that_never_arrived_waits_for_a_person() {
    let floor = kiran_with(65).await;
    floor.xts.fail_next(Call::Place, Failure::Status(502), 1);
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until("it is sent", 1, async |floor| !floor.on_their_way().await.is_empty()).await;
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(5)).await;
    assert_eq!(floor.xts.orders().len(), 1);
    assert_eq!(floor.beside_the_limit().await[0].0, NOT_SOLD);
    floor.end_live().await;
}

/// Rule 18 of part 6: what a person cancelled is not sent again, whether the broker had it or not.
#[tokio::test]
async fn rule_28_a_close_at_a_limit_that_a_person_cancels_does_not_come_back() {
    let floor = kiran_with(65).await;
    floor.xts.fail_next(Call::Place, Failure::TooSoon, 5);
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until("it waits", 1, async |floor| !floor.on_their_way().await.is_empty()).await;
    floor.mirroring().cancel_all(floor.asha).await.unwrap();
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(8)).await;
    assert_eq!(floor.xts.orders().len(), 1);
    // The Close of the person is cancelled in the market.
    floor.xts.set_filling(Filling::Never);
    assert_eq!(floor.press(&all(What::Close)).await, [SENT]);
    floor.until_at_broker(2).await;
    floor.mirroring().cancel_all(floor.asha).await.unwrap();
    floor.until_over().await;
    floor.xts.set_filling(Filling::AtOnce);
    floor.go_on_for(Duration::from_secs(4)).await;
    assert_eq!(floor.since(1), ["TC0101 0 of -65 Cancelled"]);
    assert_eq!(floor.beside_the_limit().await[0].0, NOT_SOLD);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_28_a_close_at_a_limit_that_the_kill_switch_cancels_does_not_come_back() {
    let floor = kiran_with(65).await;
    floor.xts.set_filling(Filling::Never);
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until_at_broker(2).await;
    floor.mirroring().kill(floor.asha).await.unwrap();
    floor.until_over().await;
    floor.xts.set_filling(Filling::AtOnce);
    floor.go_on_for(Duration::from_secs(8)).await;
    let told = floor.beside_the_limit().await;
    assert_eq!((told.len(), told[0].0.as_str()), (1, NOT_SOLD));
    floor.mirroring().release(floor.asha).await.unwrap();
    floor.start().await;
    floor.go_on_for(Duration::from_secs(4)).await;
    assert_eq!(floor.since(1), ["TC0101 0 of -65 Cancelled"]);
    assert_eq!(floor.beside_the_limit().await, told);
    floor.end_live().await;
}

/// A person allowed the client again, so the next limit is a new one.
#[tokio::test]
async fn rule_28_after_a_refused_close_the_next_limit_tries_again() {
    let floor = kiran_with(65).await;
    floor.xts.refuse_next_order("RMS:Blocked for trading");
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until_at_broker(2).await;
    floor.until_over().await;
    let client = floor.risk("Kiran Rao").await.id;
    floor.app.engine.risk().allow_again(floor.asha, client, Some("4000")).await.unwrap();
    floor.go_on_for(Duration::from_secs(4)).await;
    assert_eq!(floor.since(1), ["TC0101 0 of -65 Rejected"]);
    floor.price(CALL, 2_035).await;
    floor.until_at_broker(3).await;
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(4)).await;
    assert_eq!(floor.since(2), ["TC0101 -65 of -65 Filled"]);
    assert_eq!(floor.beside_the_limit().await, []);
    floor.end_live().await;
}

/// The broker never had the order, so nothing of it can come later.
#[tokio::test]
async fn rule_28_a_close_at_a_limit_that_never_went_out_is_tried_again() {
    let floor = kiran_with(65).await;
    floor.xts.fail_next(Call::Place, Failure::TooSoon, 25);
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until("the first order is dropped", 1, async |floor| floor.titles().await.len() == 2).await;
    assert_eq!(floor.since(1), [""; 0]);
    let to_do = "The app tries again. To close it now, press Close on the Positions page.";
    assert_eq!(floor.beside_the_limit().await, [(NOT_SOLD.to_owned(), to_do.to_owned())]);
    floor.until_at_broker(2).await;
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(4)).await;
    assert_eq!(floor.since(1), ["TC0101 -65 of -65 Filled"]);
    assert_eq!(floor.beside_the_limit().await, []);
    floor.end_live().await;
}

#[tokio::test]
async fn rule_33_closing_at_a_limit_waits_for_resume() {
    let floor = kiran_with(65).await;
    floor.mirroring().pause(floor.asha).await.unwrap();
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until_stopped("Kiran Rao").await;
    floor.go_on_for(Duration::from_secs(8)).await;
    assert_eq!(floor.xts.orders().len(), 1, "nothing goes out by itself in a pause");
    let to_do = "The app goes on trying. To close it now, press Close on the Positions page.";
    assert_eq!(floor.beside_the_limit().await, [(STILL_HOLDS.to_owned(), to_do.to_owned())]);
    floor.mirroring().resume(floor.asha).await.unwrap();
    floor.until_at_broker(2).await;
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(3)).await;
    assert_eq!(floor.since(1), ["TC0101 -65 of -65 Filled"]);
    assert_eq!(floor.beside_the_limit().await, []);
    floor.end_live().await;
}

/// A pause comes while the app takes a partly filled order out of the market to send the rest at a new price.
#[tokio::test]
async fn rule_33_the_rest_of_a_close_at_a_limit_waits_for_resume_too() {
    let floor = kiran_with(130).await;
    let before = floor.xts.orders().len();
    floor.xts.set_filling(Filling::Part(65));
    floor.xts.ignore_cancels(true);
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until_at_broker(before + 1).await;
    floor.go_on_for(Duration::from_secs(3)).await;
    floor.mirroring().pause(floor.asha).await.unwrap();
    floor.xts.ignore_cancels(false);
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(2)).await;
    assert_eq!(floor.since(before), ["TC0101 -65 of -130 Cancelled"]);
    let problems = floor.open_problems().await;
    let rest = problems.iter().find(|problem| problem.title == NOT_SOLD).unwrap();
    assert_eq!(rest.details.as_deref(), Some("Not sent: mirroring was paused or stopped."));
    floor.mirroring().resume(floor.asha).await.unwrap();
    floor.until_at_broker(before + 2).await;
    floor.until_over().await;
    floor.go_on_for(Duration::from_secs(3)).await;
    assert_eq!(floor.since(before + 1), ["TC0101 -65 of -65 Filled"]);
    assert_eq!(floor.beside_the_limit().await, []);
    floor.end_live().await;
}

/// Rule 28: never on an answer of the broker that is older than three seconds.
#[tokio::test]
async fn rule_28_closing_at_a_limit_asks_a_slow_broker_again_first() {
    let floor = kiran_with(65).await;
    // With another position in it, an answer without the call is believed at once.
    floor.give("TC0101", OTHER, 65);
    floor.mirroring().pause(floor.asha).await.unwrap();
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until_stopped("Kiran Rao").await;
    // The client closes it alone, and the answer that shows it takes long. It is asked for within a second.
    floor.xts.fail_next(Call::Positions, Failure::Delay(Duration::from_millis(4_500)), 1);
    floor.go_on_for(Duration::from_millis(1_500)).await;
    floor.give("TC0101", CALL, 0);
    floor.go_on_for(Duration::from_secs(2)).await;
    assert_eq!(floor.page().await.clients[0].rows[0].has, Some(65), "the last answer");
    floor.mirroring().resume(floor.asha).await.unwrap();
    floor.go_on_for(Duration::from_secs(5)).await;
    assert_eq!(floor.xts.orders().len(), 1, "it would have sold what the client no longer has");
    assert_eq!(floor.page().await.clients[0].rows[0].has, Some(0));
    floor.end_live().await;
}

#[tokio::test]
async fn rule_26_an_entry_in_the_market_is_cancelled_at_the_limit() {
    let mut floor = Floor::live(&[KIRAN]).await;
    floor.trade_live(CALL, 65).await;
    floor.until_held(&[held("Kiran Rao", CALL, 65)]).await;
    floor.stop_at_a_loss_of("Kiran Rao", "1500").await;
    floor.until_ready().await;
    floor.xts.set_filling(Filling::Never);
    floor.trade_live(OTHER, 65).await;
    floor.until_at_broker(2).await;
    floor.price(CALL, AT_THE_LIMIT).await;
    floor.until_over().await;
    floor.xts.set_filling(Filling::AtOnce);
    floor.go_on_for(Duration::from_secs(2)).await;
    assert_eq!(floor.since(1), ["TC0101 0 of 65 Cancelled"]);
    let prices = floor.xts.orders()[1].prices.len();
    assert!(prices <= 5, "at once, not after five changes of its price: {prices}");
    let problems = floor.open_problems().await;
    let entry = problems.iter().find(|problem| problem.title.starts_with("Kiran Rao did not get all of")).unwrap();
    let words = entry.details.as_deref().unwrap_or_default();
    assert!(words.starts_with("Given up: the loss limit"), "{words}");
    floor.end_live().await;
}
