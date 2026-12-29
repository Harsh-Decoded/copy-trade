//! What the broker says about the clients and the master in LIVE (rules 1, 3, 5, 10, 20 and 25 of part 7), against a
//! pretend XTS. Every position here is one that the test gave to an account.

mod support;

use std::collections::BTreeSet;
use std::time::Duration;

use engine::clock::Clock;
use engine::corrections::Corrections;
use engine::corrections::table::{Ask, Confirmed, What};
use engine::corrections::view::{Outcome, PositionsView, StandingView};
use engine::platform::config::Mode;
use engine::risk::LimitsDraft;
use engine::risk::view::StateView;
use fake_xts::{Call, DEALER, Failure, Listed, contracts_of};
use jiff::civil::date;
use support::floor::{Floor, KIRAN, MEERA, SANJAY, nifty_call, pause};

const CALL: i64 = 26_000;
const OTHER: i64 = 26_100;

fn ask(what: What) -> Ask {
    Ask { what, ..Ask::EVERYTHING }
}

/// "Kiran Rao: 65 of 130, Missing { units: 65 }".
fn rows(view: &PositionsView) -> Vec<String> {
    let number = |units: Option<i64>| units.map_or_else(|| "?".to_owned(), |units| units.to_string());
    let of = |name: &str, row: &engine::corrections::view::PositionRow| {
        format!("{name}: {} of {}, {:?}", number(row.has), number(row.should), row.standing)
    };
    view.clients.iter().flat_map(|client| client.rows.iter().map(|row| of(&client.name, row))).collect()
}

impl Floor {
    fn corrections(&self) -> &Corrections {
        self.app.engine.corrections()
    }

    async fn view(&self) -> PositionsView {
        self.corrections().overview(self.asha, None).await.unwrap()
    }

    /// The broker holds `units` of a call for an account, bought at 84.35.
    fn give(&self, account: &str, strike: i64, units: i64) {
        self.xts.set_position(account, nifty_call(strike).number, "NRML", units, 8_435);
    }

    /// Until the page shows this, with time going on. The price of a new contract can take 20 seconds and more, because
    /// the app keeps its requests for prices apart.
    async fn until(&self, what: &str, is_so: impl Fn(&PositionsView) -> bool) -> PositionsView {
        for _ in 0..450 {
            let view = self.view().await;
            if is_so(&view) {
                return view;
            }
            self.app.clock.advance(Duration::from_millis(100));
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("never: {what}: {:#?}", self.view().await);
    }

    async fn until_all_read(&self) -> PositionsView {
        // An answer that came right after a fill does not count yet: the row then says that an order is on its way.
        let counts = |view: &PositionsView| {
            let mut rows = view.clients.iter().flat_map(|client| &client.rows);
            rows.all(|row| row.standing != StandingView::OnItsWay)
        };
        self.until("everybody is read", |view| view.clients.iter().all(|one| one.not_read.is_none()) && counts(view))
            .await
    }

    async fn until_priced(&self) {
        self.until("prices", |view| view.clients.iter().all(|one| one.rows[0].last_price.is_some())).await;
    }

    async fn confirmed(&self, ask: &Ask) -> Vec<Confirmed> {
        let lines = self.corrections().preview(self.asha, ask).await.unwrap().lines;
        assert!(lines.iter().all(|line| line.refused.is_none()), "{lines:?}");
        let of = |line: &engine::corrections::view::LineView| Confirmed {
            client_id: line.client_id,
            key: line.key.clone(),
            from: line.from,
            to: line.to,
        };
        lines.iter().map(of).collect()
    }

    /// A press, a moment after the last answer of the broker.
    async fn press(&self, what: What, mode: Mode, lines: Vec<Confirmed>) -> Vec<(Outcome, Option<String>)> {
        self.app.clock.advance(Duration::from_secs(1));
        let sent = self.corrections().send(self.asha, what, mode, lines).await.unwrap();
        sent.into_iter().map(|one| (one.outcome, one.words)).collect()
    }
}

#[tokio::test]
async fn rule_1_in_live_the_broker_says_what_each_client_has() {
    let mut floor = Floor::running(&[KIRAN, MEERA, SANJAY]).await;
    floor.trade(CALL, 130).await;
    let in_test = floor.view().await;
    assert_eq!((in_test.mode, in_test.clients[0].read_at), (Mode::Test, None));
    assert!(floor.xts.stats().positions_reads.is_empty(), "in TEST nobody is asked");

    floor.give("TC0101", CALL, 130);
    floor.give("TC0102", CALL, 195);
    floor.give("TC0103", CALL, 65);
    floor.give("TC0103", OTHER, 30);
    floor.go_live().await;
    let first = floor.view().await;
    assert!(first.clients.iter().all(|one| one.not_read.is_some()), "nothing is known before the first answer");
    assert_eq!(first.total, None);
    let view = floor.until_all_read().await;
    assert_eq!(
        rows(&view),
        [
            "Kiran Rao: 130 of 130, Matches",
            "Meera Joshi: 195 of 260, Missing { units: 65 }",
            "Sanjay Patel: 65 of 65, Matches",
            "Sanjay Patel: 30 of ?, ClientsOwn",
        ]
    );
    // One client a second, the one that waits longest first.
    let reads = floor.xts.stats().positions_reads;
    let named: BTreeSet<_> = reads[..3].iter().flatten().map(String::as_str).collect();
    assert_eq!(named, BTreeSet::from(["TC0101", "TC0102", "TC0103"]));
    // Rule 6: what the client trades alone in the same contract shows as a difference.
    floor.give("TC0101", CALL, 195);
    let has_more = |view: &PositionsView| view.clients[0].rows[0].standing == StandingView::TooMany { units: 65 };
    floor.until("the client bought more", has_more).await;
    // The price of what only the client holds is followed too.
    floor.until("a price", |view| view.clients[2].rows.iter().all(|row| row.last_price.is_some())).await;
    floor.end().await;
}

#[tokio::test]
async fn rule_10_the_broker_is_asked_again_right_before_sending() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    floor.trade(CALL, 65).await;
    floor.until_priced().await;
    let in_test = floor.confirmed(&ask(What::Close)).await;
    floor.give("TC0101", CALL, 65);
    floor.give("TC0102", CALL, 130);
    floor.go_live().await;
    floor.until_all_read().await;
    floor.until_priced().await;

    let answers = floor.press(What::Close, Mode::Test, in_test).await;
    let words = "The app was switched between TEST and LIVE since you looked. Look at the positions again.";
    assert_eq!(answers, vec![(Outcome::Changed, Some(words.to_owned())); 2], "TEST never becomes a real order");

    // The client closes it alone while the person reads the question.
    let seen = floor.confirmed(&ask(What::Close)).await;
    floor.give("TC0101", CALL, 0);
    floor.give("TC0102", CALL, 65);
    let answers = floor.press(What::Close, Mode::Live, seen).await;
    let outcomes: Vec<_> = answers.iter().map(|(outcome, words)| (*outcome, words.as_deref().unwrap_or(""))).collect();
    assert_eq!(
        outcomes,
        [
            (Outcome::NotSent, "There is nothing to do any more."),
            (Outcome::Changed, "The quantity has changed. Look at the new one and confirm it.")
        ]
    );
    floor.end().await;
}

#[tokio::test]
async fn rule_18_what_cannot_go_in_time_is_dropped() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    floor.trade(CALL, 65).await;
    floor.give("TC0101", CALL, 65);
    floor.give("TC0102", CALL, 130);
    floor.go_live().await;
    floor.until_all_read().await;
    floor.until_priced().await;
    let seen = floor.confirmed(&ask(What::Close)).await;
    // The second client is asked a second after the first one. Meanwhile the computer stands still for a minute.
    let asked = floor.xts.stats().positions_reads.len();
    let stands_still = async {
        while floor.xts.stats().positions_reads.len() == asked {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        floor.app.clock.advance(Duration::from_secs(60));
    };
    let (answers, ()) = tokio::join!(floor.press(What::Close, Mode::Live, seen), stands_still);
    let words = "It could not be sent in time, so it was dropped. Press it again.";
    assert_eq!(answers[1], (Outcome::NotSent, Some(words.to_owned())));
    floor.end().await;
}

/// The look at the broker on which a press was decided holds for 20 seconds, also while the desk tries to send the order.
#[tokio::test]
async fn rule_18_a_close_that_the_broker_does_not_take_in_time_is_dropped_and_can_be_pressed_again() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 65).await;
    floor.give("TC0101", CALL, 65);
    floor.go_live().await;
    floor.until_all_read().await;
    floor.until_priced().await;
    let seen = floor.confirmed(&ask(What::Close)).await;
    floor.xts.fail_next(Call::Place, Failure::TooSoon, 25);
    assert_eq!(floor.press(What::Close, Mode::Live, seen).await, [(Outcome::Sent, None)]);
    let pressed = floor.app.clock.now();
    let view = floor.until_all_read().await;
    let tried = floor.app.clock.now().duration_since(pressed).as_secs();
    assert!((19..=25).contains(&tried), "tried for {tried} seconds");
    assert_eq!(view.clients[0].rows[0].has, Some(65));
    assert_eq!(floor.xts.orders(), []);

    let seen = floor.confirmed(&ask(What::Close)).await;
    assert_eq!(floor.press(What::Close, Mode::Live, seen).await, [(Outcome::Sent, None)]);
    floor.until("the position is closed", |view| view.clients[0].rows[0].has == Some(0)).await;
    assert_eq!(floor.xts.orders().iter().map(|order| order.filled).collect::<Vec<_>>(), [-65]);
    floor.end().await;
}

#[tokio::test]
async fn rule_3_a_client_that_cannot_be_read_gets_no_order_and_holds_up_no_other() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    floor.trade(CALL, 65).await;
    floor.give("TC0101", CALL, 65);
    floor.give("TC0102", CALL, 130);
    floor.go_live().await;
    floor.until_all_read().await;
    floor.until_priced().await;
    let seen = floor.confirmed(&ask(What::Close)).await;

    // Refused for one account: the next one is asked as usual.
    floor.xts.fail_next(Call::Positions, Failure::Refused("Account is blocked"), 1);
    let answers = floor.press(What::Close, Mode::Live, seen[..1].to_vec()).await;
    let not_read = "The broker's positions cannot be read now, so it is not known what the client has.";
    assert_eq!(answers, [(Outcome::NotSent, Some(not_read.to_owned()))]);

    // The server is away: known at once for every client of the log in, and shown once the last answer is too old.
    floor.xts.set_away(true);
    let answers = floor.press(What::Close, Mode::Live, seen).await;
    assert_eq!(answers, vec![(Outcome::NotSent, Some(not_read.to_owned())); 2]);
    floor.app.clock.advance(Duration::from_secs(31));
    let view = floor.view().await;
    assert_eq!(view.total, None);
    for client in &view.clients {
        assert_eq!(client.rows[0].standing, StandingView::NotRead);
        assert!(client.not_read.as_ref().unwrap().words.starts_with("The server"), "{client:?}");
    }
    floor.xts.set_away(false);
    floor.until_all_read().await;

    // Another program takes the key: the reason is the one of the log in.
    floor.xts.take_key(&DEALER);
    floor.app.clock.advance(Duration::from_secs(31));
    let says = |view: &PositionsView| {
        let words = view.clients[0].not_read.as_ref().map(|why| why.words.clone());
        words.is_some_and(|words| words.starts_with("The log in “Office dealer” was logged out by another program"))
    };
    floor.until("the log in is taken", says).await;
    floor.end().await;
}

#[tokio::test]
async fn rule_25_in_live_the_limits_count_the_whole_account() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(CALL, 65).await;
    floor.price(CALL, 8_435).await;
    floor.price(OTHER, 8_435).await;
    let risk = floor.app.engine.risk();
    let client = risk.overview(floor.asha).await.unwrap().clients.swap_remove(0);
    let draft = LimitsDraft {
        client_id: client.id,
        is_on: true,
        loss: "2000".into(),
        profit: String::new(),
        version: client.version,
    };
    risk.save_limits(floor.asha, &draft).await.unwrap();
    floor.give("TC0101", CALL, 65);
    // Bought without the app.
    floor.give("TC0101", OTHER, 650);
    floor.go_live().await;
    let view = floor.until_all_read().await;
    assert_eq!(view.total.as_deref(), Some("0.00"));
    floor.price(OTHER, 8_035).await;
    let risk = floor.app.engine.risk();
    for _ in 0..200 {
        let state = &risk.overview(floor.asha).await.unwrap().clients[0].state;
        if matches!(state, StateView::OnlyClosing { .. }) {
            floor.end().await;
            return;
        }
        floor.app.clock.advance(Duration::from_millis(50));
        pause().await;
    }
    panic!("a loss of 2,600 does not stop it");
}

#[tokio::test]
async fn rule_20_the_master_is_compared_where_a_dealers_log_in_sees_it() {
    let mut floor = Floor::with_master("TC0112", &[KIRAN]).await;
    floor.start().await;
    floor.trade(CALL, 65).await;
    floor.give("TC0112", CALL, 65);
    floor.give("TC0112", OTHER, 650);
    let differs = |view: &PositionsView| view.master_differs.is_some();
    // In TEST too: it only reads.
    let view = floor.until("the older position is found", differs).await;
    let found = view.master_differs.unwrap();
    assert_eq!(found.log_in, "Office dealer");
    let rows: Vec<_> = found.rows.iter().map(|row| (row.contract.as_str(), row.counted, row.at_broker)).collect();
    assert_eq!(rows, [("NIFTY 29 Dec 2026 26100 CE", 0, 650)]);

    let corrections = floor.corrections();
    let mut other = found.rows.clone();
    other[0].at_broker = 65;
    let refused = corrections.take_over(floor.asha, 1, &other).await.unwrap_err();
    assert_eq!((refused.status, refused.code.as_str()), (409, "master.not_taken_over"));
    corrections.take_over(floor.asha, 1, &found.rows).await.unwrap();
    let view = floor.view().await;
    assert_eq!(view.master_differs, None);
    assert!(view.rows.iter().any(|row| row.contract.ends_with("26100 CE") && row.units == 650));
    // It is no trade of the master, so no client gets it.
    assert!(view.clients[0].rows.iter().all(|row| !row.contract.ends_with("26100 CE") || row.has == Some(0)));
    floor.end().await;
}

#[tokio::test]
async fn rule_20_what_todays_list_does_not_name_is_no_difference_of_the_master() {
    let mut floor = Floor::with_master("TC0112", &[KIRAN]).await;
    floor.start().await;
    floor.trade(CALL, 65).await;
    // This strike came during the day: the file names it, and the broker gives only its number.
    let unlisted = 31_000;
    floor.trade(unlisted, 65).await;
    let mut contracts = contracts_of(date(2026, 12, 28));
    let new = contracts.iter().find(|one| one.line.contains("|NIFTY26DEC26200CE|")).unwrap().clone();
    contracts.retain(|one| one.number != new.number);
    contracts.push(Listed { number: 999_999, line: new.line.replace("26200", "31000"), ..new });
    floor.xts.set_contracts(contracts);
    floor.give("TC0112", CALL, 65);
    floor.xts.set_position("TC0112", 999_999, "NRML", 65, 8_435);
    floor.give("TC0112", OTHER, 650);
    let view = floor.until("the older position is found", |view| view.master_differs.is_some()).await;
    let rows: Vec<_> = view.master_differs.unwrap().rows.into_iter().map(|row| (row.contract, row.at_broker)).collect();
    assert_eq!(rows, [("NIFTY 29 Dec 2026 26100 CE".to_owned(), 650)]);
    floor.end().await;
}

#[tokio::test]
async fn rule_28_what_the_client_closed_alone_is_no_position_that_a_limit_could_not_close() {
    let mut floor = Floor::running(&[KIRAN]).await;
    let risk = floor.app.engine.risk();
    let version = risk.overview(floor.asha).await.unwrap().at_limit.version;
    risk.save_at_limit(floor.asha, true, version).await.unwrap();
    let client = risk.overview(floor.asha).await.unwrap().clients.swap_remove(0);
    let draft = LimitsDraft {
        client_id: client.id,
        is_on: true,
        loss: "2000".into(),
        profit: String::new(),
        version: client.version,
    };
    risk.save_limits(floor.asha, &draft).await.unwrap();
    floor.trade(CALL, 65).await;
    floor.price(CALL, 8_435).await;
    floor.price(OTHER, 8_435).await;
    // Of the app's 65 nothing is there any more, and the client bought something else.
    floor.give("TC0101", OTHER, 650);
    floor.go_live().await;
    floor.app.engine.mirroring().start(floor.asha, Mode::Live).await.unwrap();
    floor.until_all_read().await;
    floor.price(OTHER, 8_035).await;
    let stopped = "Kiran Rao reached its loss limit ₹2,000 with −₹2,600";
    for _ in 0..80 {
        floor.app.clock.advance(Duration::from_millis(100));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    floor.until_problems(&[stopped]).await;
    floor.end().await;
}
