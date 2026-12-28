//! The rules of part 5: what a master trades reaches its clients as pretend orders. Against a real database, made-up
//! trade files and a pretend XTS that gives the prices and the contract list.

mod support;

#[path = "mirroring_days/mod.rs"]
mod whole_days;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use domain::master_file::{FileKind, file_of_day};
use domain::mirroring::{Product, Segment};
use domain::rights::AccessRight;
use engine::access::SessionId;
use engine::accounts::LogInTest;
use engine::accounts::forms::{ClientDraft, LogInDraft, RoundingChoice, SizeKind};
use engine::clock::Clock;
use engine::market_data::{FeedDraft, FeedTest};
use engine::master::view::Notice;
use engine::master::{Choice, Decision, MasterChange};
use engine::mirroring::view::{DashboardView, OrdersQuery, OrdersView, StepLine};
use engine::mirroring::{Mirroring, RulesDraft, Run};
use engine::problem::Problem;
use engine::problems::view::{ProblemRow, ProblemsQuery};
use engine::status::Light;
use fake_xts::{API_VERSION, DEALER, FakeXts, MARKET_DATA, contracts_of};
use jiff::ToSpan;
use jiff::civil::date;
use rust_decimal::Decimal;
use sqlx::Row;
use support::{ADMIN_PASSWORD, TestApp, bought, trade_files};

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

fn client(log_in_id: i64, master_id: i64, name: &str, account: &str, times: &str) -> ClientDraft {
    ClientDraft {
        id: None,
        log_in_id,
        master_id: Some(master_id),
        name: name.into(),
        is_pro: false,
        code: account.into(),
        size_kind: SizeKind::Times,
        size: times.into(),
        rounding: RoundingChoice::Down,
        at_least_one_lot: false,
        largest_position: String::new(),
        largest_order: String::new(),
        segments: BTreeSet::from([Segment::NseFo, Segment::BseFo]),
        products: BTreeSet::from([Product::Nrml, Product::Mis]),
        other_product: None,
        low_funds: "0".into(),
        version: None,
    }
}

/// What the app counts for one client in one contract.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    client: String,
    strike: i64,
    held: i64,
    filled: i64,
    is_waiting: bool,
}

fn held(client: &str, strike: i64, units: i64) -> Held {
    Held { client: client.into(), strike, held: units, filled: units, is_waiting: false }
}

/// An office at work: a master with a trade file, an XTS log in, live prices and the contract list of the day.
struct Floor {
    app: TestApp,
    asha: SessionId,
    xts: FakeXts,
    log_in: i64,
    folder: PathBuf,
    file: PathBuf,
    trades: u32,
}

impl Floor {
    async fn new(clients: &[(&str, &str, &str)]) -> Self {
        let (app, asha) = TestApp::with_admin().await;
        let xts = FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap();
        let clock = app.clock.clone();
        xts.set_time_source(move || clock.now());
        let master = app.master(asha).await;
        // Somebody else's trade, as every file of a dealer has them.
        let other = bought(900, 26000, 65, "OTHER1");
        let files = trade_files(FileKind::Xts, "TESTM1", &[(Segment::NseFo, other)]);
        let folder = PathBuf::from(&files.folder);
        let file = folder.join(file_of_day(FileKind::Xts, Segment::NseFo, date(2026, 12, 28)));
        master.save(asha, &files).await.unwrap();
        let master = app.master_view(asha).await.id;
        let mut floor = Self { app, asha, xts, log_in: 0, folder, file, trades: 0 };
        floor.connect().await;
        for (name, account, times) in clients {
            floor.save_client(&client(floor.log_in, master, name, account, times)).await;
        }
        floor
    }

    /// Running, with these clients.
    async fn running(clients: &[(&str, &str, &str)]) -> Self {
        let floor = Self::new(clients).await;
        floor.start().await;
        floor
    }

    async fn connect(&mut self) {
        let feed = self.app.engine.market_data();
        let draft = FeedDraft {
            server: self.xts.address(),
            key: MARKET_DATA.key.into(),
            secret: MARKET_DATA.secret.into(),
            version: None,
        };
        let FeedTest::Works { id, .. } = feed.test(self.asha, &draft).await.unwrap() else { panic!("no prices") };
        feed.save(self.asha, &draft, id).await.unwrap();
        let accounts = self.app.engine.accounts();
        let draft = LogInDraft {
            id: None,
            name: "Office dealer".into(),
            server: self.xts.address(),
            api_version: API_VERSION.into(),
            key: DEALER.key.into(),
            secret: DEALER.secret.into(),
            version: None,
        };
        let LogInTest::Works { id, .. } = accounts.test_log_in(self.asha, &draft).await.unwrap() else {
            panic!("no log in")
        };
        accounts.save_log_in(self.asha, &draft, Some(id)).await.unwrap();
        self.log_in = accounts.overview(self.asha).await.unwrap().log_ins[0].id;
        for _ in 0..400 {
            let view = feed.overview(self.asha).await.unwrap();
            if view.lists.iter().all(|list| list.state.light == Light::Ok) {
                return;
            }
            pause().await;
        }
        panic!("the contract list never came");
    }

    async fn save_client(&self, draft: &ClientDraft) {
        let accounts = self.app.engine.accounts();
        accounts.test_client(self.asha, draft).await.unwrap();
        accounts.save_client(self.asha, draft).await.unwrap();
        let clients = accounts.overview(self.asha).await.unwrap().clients;
        let id = clients.iter().find(|client| client.name == draft.name).unwrap().id;
        accounts.switch_client(self.asha, id, true).await.unwrap();
    }

    fn mirroring(&self) -> &Mirroring {
        self.app.engine.mirroring()
    }

    async fn start(&self) {
        self.mirroring().start(self.asha).await.unwrap();
        // The next trade is newer than the start.
        self.app.clock.advance(Duration::from_secs(1));
    }

    fn write(&self, line: &str) {
        let mut file = std::fs::OpenOptions::new().append(true).create(true).open(&self.file).unwrap();
        file.write_all(line.as_bytes()).unwrap();
    }

    fn line(&mut self, strike: i64, units: i64) -> String {
        self.trades += 1;
        let at = self.app.clock.now().to_zoned_datetime(domain::ist::ist()).strftime("%d %b %Y %H:%M:%S");
        let (side, number) = (if units > 0 { 1 } else { 2 }, self.trades);
        let units = units.abs();
        format!("{number},11,,NIFTY,29DEC2026,{strike},CE,,,,,,,{side},{units},84.35,,TESTM1,,,,{at},,{number},,,\r\n")
    }

    /// The master trades a NIFTY call: above zero it buys. Waits until the app has worked it out.
    async fn trade(&mut self, strike: i64, units: i64) {
        self.app.clock.advance(Duration::from_secs(1));
        let line = self.line(strike, units);
        self.write(&line);
        self.until_read().await;
    }

    async fn until_read(&self) {
        let mut conn = self.app.connection().await;
        for _ in 0..400 {
            let read: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM master_trade WHERE passed_on_at IS NOT NULL AND withdrawn_at IS NULL",
            )
            .fetch_one(&mut conn)
            .await
            .unwrap();
            let unsent: i64 = sqlx::query_scalar("SELECT count(*) FROM client_order WHERE ended_at IS NULL")
                .fetch_one(&mut conn)
                .await
                .unwrap();
            if read == i64::from(self.trades) && unsent == 0 {
                return;
            }
            pause().await;
        }
        panic!("the trade was never worked out");
    }

    async fn positions(&self) -> Vec<Held> {
        let mut conn = self.app.connection().await;
        let rows = sqlx::query(
            "SELECT name, strike::bigint AS strike, held, filled, is_waiting FROM client_position \
             JOIN client_account USING (client_id) ORDER BY strike, client_id",
        )
        .fetch_all(&mut conn)
        .await
        .unwrap();
        rows.iter()
            .map(|row| Held {
                client: row.get("name"),
                strike: row.get("strike"),
                held: row.get("held"),
                filled: row.get("filled"),
                is_waiting: row.get("is_waiting"),
            })
            .collect()
    }

    async fn dashboard(&self) -> DashboardView {
        self.mirroring().dashboard(self.asha).await.unwrap()
    }

    async fn orders(&self, text: &str) -> OrdersView {
        let query = OrdersQuery { text: text.into(), ..OrdersQuery::default() };
        self.mirroring().orders(self.asha, &query).await.unwrap()
    }

    /// The newest master trade as "client: result, units, words".
    async fn newest(&self) -> Vec<String> {
        lines(&self.orders("").await.steps[0])
    }

    async fn open_problems(&self) -> Vec<ProblemRow> {
        let query = ProblemsQuery { only_open: true, before: None };
        self.app.engine.problems().list(self.asha, query).await.unwrap().rows
    }

    async fn until_problems(&self, titles: &[&str]) -> Vec<ProblemRow> {
        for _ in 0..400 {
            let open = self.open_problems().await;
            if open.iter().map(|problem| problem.title.as_str()).eq(titles.iter().copied()) {
                return open;
            }
            pause().await;
        }
        panic!("the open problems are {:#?}", self.open_problems().await);
    }

    async fn restart(&mut self) {
        self.app.restart().await;
        self.asha = self.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    }

    async fn end(self) {
        assert!(self.xts.stats().other_calls.is_empty(), "no order call: {:?}", self.xts.stats().other_calls);
        self.app.end().await;
    }
}

fn lines(step: &StepLine) -> Vec<String> {
    let line = |result: &engine::mirroring::view::ResultLine| {
        let words = result.words.as_deref().map_or_else(String::new, |words| format!(", {words}"));
        format!("{}: {} {}{words}", result.client, result.mark.words, result.units)
    };
    step.results.iter().map(line).collect()
}

async fn pause() {
    tokio::time::sleep(Duration::from_millis(25)).await;
}

const KIRAN: (&str, &str, &str) = ("Kiran Rao", "TC0101", "1");
const MEERA: (&str, &str, &str) = ("Meera Joshi", "TC0102", "2");
const SANJAY: (&str, &str, &str) = ("Sanjay Patel", "TC0103", "0.5");

#[tokio::test]
async fn rule_2_nothing_starts_before_everything_that_must_be_there_is_there() {
    let (app, asha) = TestApp::with_admin().await;
    let mirroring = app.engine.mirroring();
    let check = mirroring.start_check(asha).await.unwrap();
    assert!(!check.can_start);
    let red: Vec<&str> = check.checks.iter().filter(|one| one.mark.light == Light::Bad).map(|one| one.about).collect();
    assert_eq!(red, ["files", "master", "contracts", "clients"]);
    assert_eq!(code(mirroring.start(asha).await), "mirroring.not_ready");
    assert_eq!(
        app.last_record().await,
        "asha | Start of mirroring refused | Not ready: Trade files, Master, Contract list, Clients"
    );
    assert_eq!(mirroring.now(asha).await.unwrap().run, Run::Stopped);
    app.end().await;
}

#[tokio::test]
async fn rules_7_to_9_every_client_gets_the_masters_trade_in_its_own_size_at_the_price_of_the_moment() {
    let mut floor = Floor::running(&[KIRAN, MEERA, SANJAY]).await;
    let check = floor.mirroring().start_check(floor.asha).await.unwrap();
    assert!(check.can_start, "{check:#?}");
    floor.trade(26000, 130).await;
    let holds = [held("Kiran Rao", 26000, 130), held("Meera Joshi", 26000, 260), held("Sanjay Patel", 26000, 65)];
    assert_eq!(floor.positions().await, holds);
    assert_eq!(floor.newest().await, ["Kiran Rao: Filled 130", "Meera Joshi: Filled 260", "Sanjay Patel: Filled 65"]);
    floor.trade(26000, -65).await;
    let less = [held("Kiran Rao", 26000, 65), held("Meera Joshi", 26000, 130), held("Sanjay Patel", 26000, 0)];
    assert_eq!(floor.positions().await[..2], less[..2]);
    floor.trade(26000, -65).await;
    assert!(floor.positions().await.iter().all(|one| one.held == 0 && one.filled == 0));
    let view = floor.dashboard().await;
    assert!(view.clients.iter().all(|client| client.against.words == "Same as the master"), "{view:#?}");
    assert_eq!((view.counts.steps, view.counts.missed, view.counts.left_open), (3, 0, 0));
    let total: Decimal = view.clients.iter().map(|client| dec(&client.total)).sum();
    assert_eq!(dec(&view.total), total);
    floor.end().await;
}

#[tokio::test]
async fn rule_3_what_the_master_held_before_the_start_is_not_mirrored_until_it_is_flat() {
    let mut floor = Floor::new(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    assert!(floor.open_problems().await.is_empty(), "nobody expects an entry while it is stopped");
    let check = floor.mirroring().start_check(floor.asha).await.unwrap();
    assert_eq!(check.held_by_masters, 1);
    floor.start().await;
    floor.trade(26000, 65).await;
    assert!(floor.newest().await[0].starts_with("Kiran Rao: No order 0, "), "{:?}", floor.newest().await);
    floor.trade(26000, -195).await;
    floor.trade(26000, 65).await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", 26000, 65)]);
    floor.end().await;
}

#[tokio::test]
async fn rule_3_a_trade_in_the_second_of_the_start_is_mirrored() {
    let mut floor = Floor::new(&[KIRAN]).await;
    // The file writes the trade without the part of the second at which the start was pressed.
    floor.app.clock.advance(Duration::from_millis(400));
    floor.mirroring().start(floor.asha).await.unwrap();
    let line = floor.line(26000, 65);
    floor.write(&line);
    floor.until_read().await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", 26000, 65)]);
    floor.end().await;
}

#[tokio::test]
async fn rule_4_a_pause_sends_nothing_and_nothing_is_sent_for_it_later() {
    let mut floor = Floor::running(&[KIRAN, MEERA]).await;
    floor.trade(26000, 65).await;
    floor.mirroring().pause(floor.asha).await.unwrap();
    assert_eq!(code(floor.mirroring().pause(floor.asha).await), "mirroring.changed_meanwhile");
    floor.trade(26000, -65).await;
    floor.trade(26100, 65).await;
    assert_eq!(
        floor.newest().await,
        ["Kiran Rao: Missed 65, Mirroring was paused", "Meera Joshi: Missed 130, Mirroring was paused"]
    );
    let problems = floor
        .until_problems(&[
            "2 clients did not get NIFTY 29 Dec 2026 26100 CE that the master bought",
            "2 clients still hold NIFTY 29 Dec 2026 26000 CE that the master has sold",
        ])
        .await;
    assert_eq!(problems[1].mark.light, Light::Bad);
    assert!(problems[1].details.as_deref().unwrap().ends_with("Kiran Rao 65, Meera Joshi 130"));
    let view = floor.dashboard().await;
    assert_eq!((view.run.run, view.missed_in_pause), (Run::Paused, 2));
    assert_eq!(view.clients[1].against.words, "130 left open");

    floor.app.clock.advance(Duration::from_secs(5));
    floor.mirroring().resume(floor.asha).await.unwrap();
    floor.trade(26100, 65).await;
    let one: Vec<Held> = floor.positions().await.into_iter().filter(|one| one.strike == 26100).collect();
    assert!(one.iter().all(|one| one.held == 0 && one.is_waiting), "both wait until the master is flat: {one:?}");
    floor.trade(26100, -130).await;
    floor.trade(26100, 65).await;
    let kiran = floor.positions().await.into_iter().find(|one| one.strike == 26100).unwrap();
    assert_eq!(kiran, held("Kiran Rao", 26100, 65));

    floor.app.engine.problems().mark_done(floor.asha, problems[1].id).await.unwrap();
    assert_eq!(floor.dashboard().await.clients[1].against.words, "Same as the master");
    floor.end().await;
}

#[tokio::test]
async fn rule_5_a_restart_stops_mirroring_and_keeps_what_everyone_holds() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    let before = floor.dashboard().await;
    floor.restart().await;
    let view = floor.dashboard().await;
    assert_eq!((view.run.run, view.run.words.as_deref()), (Run::Stopped, Some("The app was closed")));
    assert_eq!((view.positions, &view.clients[0].closed), (1, &before.clients[0].closed));
    assert_eq!(floor.positions().await, [held("Kiran Rao", 26000, 130)]);
    // Bought back while it is stopped: the client keeps its position, and a person is told.
    floor.trade(26000, -130).await;
    floor.until_problems(&["1 client still holds NIFTY 29 Dec 2026 26000 CE that the master has sold"]).await;
    floor.end().await;
}

#[tokio::test]
async fn rule_5_an_order_that_was_never_sent_is_not_sent_after_a_restart() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    floor.app.engine.shutdown().await;
    let mut conn = floor.app.connection().await;
    // As if the PC lost its power between writing the order and sending it.
    for change in [
        "DELETE FROM order_fill",
        "UPDATE client_order SET state = 'waiting', ended_at = NULL, sent_at = NULL",
        "UPDATE client_position SET filled = 0, average = 0",
        "UPDATE mirror_state SET run = 'running', words = NULL",
    ] {
        sqlx::query(change).execute(&mut conn).await.unwrap();
    }
    floor.restart().await;
    assert_eq!(floor.newest().await, ["Kiran Rao: Not sent 0, Not sent: the app was closed before"]);
    let waits = Held { held: 0, filled: 0, is_waiting: true, ..held("Kiran Rao", 26000, 0) };
    assert_eq!(floor.positions().await, [waits]);
    floor.until_problems(&["Kiran Rao did not buy 130 NIFTY 29 Dec 2026 26000 CE"]).await;
    let view = floor.dashboard().await;
    assert_eq!(view.run.words.as_deref(), Some("The app or the PC ended without warning"));
    floor.end().await;
}

#[tokio::test]
async fn rule_12_entries_over_the_brake_wait_and_are_given_up_after_their_time() {
    let mut floor = Floor::running(&[KIRAN]).await;
    let rules = floor.mirroring().rules(floor.asha).await.unwrap().now;
    let one = RulesDraft { opening_orders: "1".into(), ..rules };
    floor.mirroring().save_rules(floor.asha, &one).await.unwrap();
    floor.trade(26000, 65).await;
    floor.trade(26100, 65).await;
    assert_eq!(floor.newest().await, ["Kiran Rao: No order 0, Waits: too many opening orders in one minute"]);
    // An exit is never held back.
    floor.trade(26000, -65).await;
    assert_eq!(floor.newest().await, ["Kiran Rao: Filled 65"]);
    floor.app.clock.advance(Duration::from_secs(40));
    floor.until_problems(&["Kiran Rao did not get all of NIFTY 29 Dec 2026 26100 CE"]).await;
    let steps = floor.orders("26100").await.steps;
    assert_eq!(lines(&steps[0]), ["Kiran Rao: Missed 65, Given up: too many opening orders in one minute"]);
    floor.end().await;
}

#[tokio::test]
async fn rule_14_a_new_day_starts_the_result_again_and_forgets_what_has_expired() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 65).await;
    floor.trade(26100, 65).await;
    floor.trade(26000, -65).await;
    let closed = floor.dashboard().await.clients[0].closed.clone();
    assert_ne!(closed, "0.00");
    floor.app.clock.advance_to(floor.app.clock.now() + 24.hours());
    floor.asha = floor.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let mut left = Vec::new();
    for _ in 0..200 {
        left = floor.positions().await;
        if left.len() == 1 {
            break;
        }
        pause().await;
    }
    assert_eq!(left, [held("Kiran Rao", 26100, 65)], "29 December is its last day");
    assert_eq!(floor.dashboard().await.clients[0].closed, "0.00");
    assert_eq!(floor.dashboard().await.run.run, Run::Running);
    floor.app.clock.advance_to(floor.app.clock.now() + 24.hours());
    for _ in 0..200 {
        if floor.positions().await.is_empty() {
            return floor.end().await;
        }
        pause().await;
    }
    panic!("an expired contract is still held: {:?}", floor.positions().await);
}

#[tokio::test]
async fn rule_16_a_file_that_is_counted_again_is_never_mirrored() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    // The dealer software writes the day again, with more in it than there was.
    let other = bought(900, 26000, 65, "OTHER1");
    std::fs::write(&floor.file, format!("{other}{}", bought(77, 26000, 195, "TESTM1"))).unwrap();
    let again = 'asked: {
        for _ in 0..400 {
            floor.app.clock.advance(Duration::from_millis(200));
            for notice in floor.app.master_view(floor.asha).await.notices {
                if let Notice::WrittenAgain(again) = notice {
                    break 'asked again;
                }
            }
            pause().await;
        }
        panic!("nobody was asked");
    };
    let new_file = Choice::NewFile;
    let decision =
        Decision { kind: again.kind, segment: again.segment, day: again.day, id: again.id, choice: new_file };
    floor.app.master(floor.asha).await.decide(floor.asha, decision).await.unwrap();
    let waits = Held { is_waiting: true, ..held("Kiran Rao", 26000, 130) };
    for _ in 0..200 {
        if floor.positions().await == [waits.clone()] {
            break;
        }
        pause().await;
    }
    assert_eq!(floor.positions().await, [waits], "no order for what the new count has more");
    assert_eq!(floor.dashboard().await.clients[0].against.words, "Waits in 1 contract");
    floor.trade(26000, 65).await;
    assert_eq!(floor.positions().await[0].held, 130, "no entry while it waits");
    floor.trade(26000, -260).await;
    assert_eq!(floor.positions().await[0].held, 0, "the exit is mirrored");
    floor.trade(26000, 65).await;
    assert_eq!(floor.positions().await, [held("Kiran Rao", 26000, 65)]);
    floor.end().await;
}

#[tokio::test]
async fn a_client_goes_to_another_master_only_while_it_holds_nothing() {
    let mut floor = Floor::running(&[KIRAN]).await;
    floor.trade(26000, 130).await;
    floor.app.add_master(floor.asha, "Second").await;
    let second = floor.app.engine.masters().overview(floor.asha).await.unwrap().masters[1].id;
    let kiran = floor.app.engine.accounts().overview(floor.asha).await.unwrap().clients.remove(0).draft;
    let moved = ClientDraft { master_id: Some(second), ..kiran };
    let save = floor.app.engine.accounts().save_client(floor.asha, &moved).await;
    assert_eq!(code(save), "client.holds_positions");
    floor.trade(26000, -130).await;
    floor.app.engine.accounts().save_client(floor.asha, &moved).await.unwrap();
    floor.trade(26000, 65).await;
    assert!(floor.positions().await.iter().all(|one| one.held == 0), "{:?}", floor.positions().await);
    assert!(floor.newest().await.is_empty(), "the first master has no client any more");
    floor.end().await;
}

#[tokio::test]
async fn another_account_becomes_the_master_only_while_mirroring_is_stopped_and_nobody_holds_anything() {
    let mut floor = Floor::running(&[KIRAN]).await;
    let change = MasterChange {
        accounts: BTreeMap::from([(FileKind::Xts, "TESTM2".to_owned())]),
        count_from: domain::ist::ist_day(floor.app.clock.now()),
        versions: BTreeMap::from([(FileKind::Xts, 1)]),
    };
    let master = floor.app.master(floor.asha).await;
    let in_the_way = async |floor: &Floor| {
        let words = floor.app.engine.masters().overview(floor.asha).await.unwrap().masters[0].in_the_way;
        let refused = master.change_master(floor.asha, &change).await.unwrap_err();
        assert_eq!((refused.code.as_str(), Some(refused.detail.as_str())), ("master.in_use", words));
        words.unwrap()
    };
    floor.trade(26000, 130).await;
    assert_eq!(in_the_way(&floor).await, "Mirroring is running or paused. Stop it first.");
    floor.mirroring().stop(floor.asha).await.unwrap();
    assert_eq!(in_the_way(&floor).await, "Clients still hold positions of this master. Close them first.");
    floor.end().await;
}

#[tokio::test]
async fn rules_17_to_19_the_orders_page_finds_a_trade_and_shows_its_whole_path() {
    let mut floor = Floor::running(&[KIRAN, SANJAY]).await;
    floor.trade(26000, 65).await;
    floor.trade(26100, 130).await;
    let found = floor.orders("26000 ce").await;
    assert_eq!(found.steps.len(), 1);
    assert_eq!(found.counts.steps, 2);
    assert_eq!(found.clients.iter().map(|one| one.size.as_str()).collect::<Vec<_>>(), ["1x", "0.5x"]);
    assert_eq!(lines(&found.steps[0]), ["Kiran Rao: Filled 65", "Sanjay Patel: No order 0, Less than one lot"]);
    assert_eq!((found.steps[0].summary.words.as_str(), found.steps[0].not_mirrored), ("1 filled", 1));
    assert!(floor.orders("banknifty").await.steps.is_empty());
    let path = floor.mirroring().path(floor.asha, found.steps[0].id).await.unwrap();
    assert_eq!((path.trades.len(), path.trades[0].line, path.trades[0].units), (1, Some(2), 65));
    let order = &path.clients[0].orders[0];
    assert_eq!((path.clients[0].held, path.clients[0].target, order.units, order.filled), (0, 65, 65, 65));
    assert_eq!(code(floor.mirroring().path(floor.asha, 999_999).await), "mirroring.no_such_step");
    let run = floor.mirroring().now(floor.asha).await.unwrap();
    let latest = run.latest.unwrap().words;
    assert!(latest.ends_with("bought 130 NIFTY 29 Dec 2026 26100 CE, mirrored to 2 clients"), "{latest}");
    floor.end().await;
}

#[tokio::test]
async fn rule_20_a_folder_that_stays_away_is_a_problem_until_it_is_back() {
    let floor = Floor::running(&[KIRAN]).await;
    let folder = floor.folder.clone();
    let hidden = folder.with_extension("away");
    std::fs::rename(&folder, &hidden).unwrap();
    for _ in 0..200 {
        floor.app.clock.advance(Duration::from_secs(1));
        if !floor.open_problems().await.is_empty() {
            break;
        }
        pause().await;
    }
    let open = floor.open_problems().await;
    assert_eq!((open.len(), open[0].mark.words.as_str()), (1, "Folder lost"), "{open:#?}");
    std::fs::rename(&hidden, &folder).unwrap();
    floor.until_problems(&[]).await;
    floor.end().await;
}

#[tokio::test]
async fn rule_24_who_only_looks_sees_everything_and_switches_nothing() {
    let floor = Floor::new(&[KIRAN]).await;
    let neha = floor.app.add(floor.asha, "neha", AccessRight::OnlyLook).await;
    let vikram = floor.app.add(floor.asha, "vikram", AccessRight::DailyWork).await;
    let mirroring = floor.mirroring();
    mirroring.dashboard(neha).await.unwrap();
    mirroring.orders(neha, &OrdersQuery::default()).await.unwrap();
    mirroring.start_check(neha).await.unwrap();
    for answer in [
        mirroring.start(neha).await,
        mirroring.pause(neha).await,
        mirroring.resume(neha).await,
        mirroring.stop(neha).await,
        floor.app.engine.problems().mark_done(neha, 1).await,
    ] {
        assert_eq!(code(answer), "access.not_allowed");
    }
    mirroring.start(vikram).await.unwrap();
    let rules = mirroring.rules(vikram).await.unwrap().now;
    assert_eq!(code(mirroring.save_rules(vikram, &rules).await), "access.not_allowed");
    mirroring.stop(vikram).await.unwrap();
    assert!(floor.app.last_record().await.starts_with("vikram | Stopped mirroring"));
    floor.end().await;
}
