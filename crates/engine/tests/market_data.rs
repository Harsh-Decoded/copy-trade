//! The rules of part 4 for the live prices and the daily contract list, against a real database and a pretend XTS.

mod support;

use std::collections::BTreeSet;
use std::time::Duration;

use domain::master_file::FileKind;
use domain::mirroring::Segment;
use domain::rights::AccessRight;
use engine::access::SessionId;
use engine::clock::Clock;
use engine::market_data::view::{FeedNotice, InstrumentsQuery, InstrumentsView, MarketDataView, PriceRow};
use engine::market_data::{FeedDraft, FeedTest, MarketData};
use engine::problem::Problem;
use engine::status::Light;
use fake_xts::{Call, Failure, FakeXts, MARKET_DATA, contracts_of};
use jiff::Timestamp;
use jiff::civil::date;
use support::{ADMIN_PASSWORD, TestApp, bought, sold, trade_files};

fn draft(xts: &FakeXts) -> FeedDraft {
    FeedDraft { server: xts.address(), key: MARKET_DATA.key.into(), secret: MARKET_DATA.secret.into(), version: None }
}

fn worked(test: FeedTest) -> uuid::Uuid {
    match test {
        FeedTest::Works { id, .. } => id,
        other => panic!("the test did not work: {other:?}"),
    }
}

fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

fn at_ist(text: &str) -> Timestamp {
    let local: jiff::civil::DateTime = text.parse().unwrap();
    local.to_zoned_datetime(domain::ist::ist()).unwrap().timestamp()
}

fn states(view: &MarketDataView) -> Vec<&str> {
    view.lists.iter().map(|row| row.state.words.as_str()).collect()
}

fn feed_state(view: &MarketDataView) -> &str {
    view.feed.as_ref().map_or("", |feed| &feed.state.words)
}

const ALL_LOADED: [&str; 4] = ["Loaded"; 4];

fn is_ready(view: &MarketDataView) -> bool {
    feed_state(view) == "Connected" && states(view) == ALL_LOADED
}

/// An app with an admin and a pretend XTS on the same clock.
struct Desk {
    app: TestApp,
    asha: SessionId,
    xts: FakeXts,
}

impl Desk {
    async fn new() -> Self {
        let (app, asha) = TestApp::with_admin().await;
        let xts = FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap();
        let clock = app.clock.clone();
        xts.set_time_source(move || clock.now());
        Self { app, asha, xts }
    }

    /// With the Market Data log in, tested and saved.
    async fn connected() -> Self {
        let desk = Self::new().await;
        desk.set_up().await;
        desk.until("connected with the list", is_ready).await;
        desk
    }

    async fn set_up(&self) {
        let test = worked(self.feed().test(self.asha, &draft(&self.xts)).await.unwrap());
        self.feed().save(self.asha, &draft(&self.xts), test).await.unwrap();
    }

    async fn read_master(&self, kind: FileKind, segment: Segment, text: String) {
        let account = if kind == FileKind::Xts { "TESTM1" } else { "TM01" };
        let draft = trade_files(kind, account, &[(segment, text)]);
        self.app.master(self.asha).await.save(self.asha, &draft).await.unwrap();
    }

    fn feed(&self) -> &MarketData {
        self.app.engine.market_data()
    }

    async fn view(&self) -> MarketDataView {
        self.feed().overview(self.asha).await.unwrap()
    }

    async fn instruments(&self, query: InstrumentsQuery) -> InstrumentsView {
        self.feed().instruments(self.asha, query).await.unwrap()
    }

    async fn until(&self, what: &str, is_so: impl Fn(&MarketDataView) -> bool) -> MarketDataView {
        for _ in 0..600 {
            let view = self.view().await;
            if is_so(&view) {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never: {what}\n{:#?}", self.view().await);
    }

    /// Gives the app time for what must not happen.
    async fn looks(&self) {
        tokio::time::sleep(Duration::from_millis(800)).await;
    }

    async fn restart(&mut self) {
        self.app.restart().await;
        self.asha = self.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    }

    /// The time passes, which ends the person's own session in the app.
    async fn go_to(&mut self, ist: &str) {
        self.app.clock.advance_to(at_ist(ist));
        self.asha = self.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    }

    async fn end(self) {
        assert!(self.xts.stats().other_calls.is_empty(), "no order call: {:?}", self.xts.stats().other_calls);
        self.app.end().await;
    }
}

fn has_price(row: &PriceRow) -> bool {
    row.last.is_some()
}

#[tokio::test]
async fn rules_3_and_18_the_prices_of_what_the_master_holds_are_live_after_a_test() {
    let desk = Desk::new().await;
    let empty = desk.view().await;
    assert_eq!((empty.light.light, empty.feed), (Light::None, None));
    assert_eq!(code(desk.feed().log_in(desk.asha).await), "market_data.not_set_up");
    let wrong = FeedDraft { secret: "wrong".into(), ..draft(&desk.xts) };
    let refused = desk.feed().test(desk.asha, &wrong).await.unwrap();
    let FeedTest::Refused { words } = refused else { panic!("{refused:?}") };
    assert!(words.contains("they must be those of Market Data"), "{words}");
    assert_eq!(
        code(desk.feed().save(desk.asha, &draft(&desk.xts), uuid::Uuid::new_v4()).await),
        "market_data.not_tested"
    );

    let lines = [bought(1, 26000, 130, "TESTM1"), bought(2, 26100, 65, "TESTM1"), sold(3, 26100, 65, "TESTM1")];
    desk.read_master(FileKind::Xts, Segment::NseFo, lines.concat()).await;
    desk.set_up().await;
    let view = desk.until("two prices", |view| view.prices.iter().filter(|row| has_price(row)).count() == 2).await;
    let rows: Vec<_> =
        view.prices.iter().map(|row| (row.contract.as_str(), row.held, row.state.words.as_str())).collect();
    assert_eq!(rows, [("NIFTY 29 Dec 2026 26000 CE", 130, "Live"), ("NIFTY 29 Dec 2026 26100 CE", 0, "Live")]);
    let feed = view.feed.unwrap();
    assert_eq!((feed.user_id.as_str(), feed.followed, feed.allowed), ("PRICETEST", 2, 500));
    assert_eq!(desk.xts.stats().subscriptions, [2], "one request for both");

    let before = view.prices[0].last.clone();
    desk.xts.move_prices();
    desk.until("a new price", |view| view.prices[0].last != before).await;
    let shown = format!("{:?}{:?}", desk.view().await, desk.app.rows().await);
    assert!(!shown.contains(MARKET_DATA.key) && !shown.contains(MARKET_DATA.secret), "rule 4");
    let records = desk.app.records().await;
    for record in [
        "asha | Changed the Market Data log in | User PRICETEST",
        "system | Loaded the contract list | NSE F&O 166, BSE F&O 83, NSE cash 4, BSE cash 4",
    ] {
        assert!(records.contains(&record.to_owned()), "{records:#?}");
    }
    desk.end().await;
}

#[tokio::test]
async fn rule_18_held_contracts_come_first_when_the_key_allows_few() {
    let desk = Desk::new().await;
    desk.xts.set_limit(1);
    let lines = [bought(1, 26000, 65, "TESTM1"), sold(2, 26000, 65, "TESTM1"), bought(3, 26100, 65, "TESTM1")];
    desk.read_master(FileKind::Xts, Segment::NseFo, lines.concat()).await;
    desk.set_up().await;
    desk.until("connected with the list", is_ready).await;
    desk.looks().await;
    assert_eq!(desk.view().await.feed.unwrap().followed, 0, "two are too many for this key");
    desk.app.clock.advance(Duration::from_secs(15));
    let view = desk.until("a price", |view| view.prices.iter().any(has_price)).await;
    let priced: Vec<_> = view.prices.iter().filter(|row| has_price(row)).map(|row| row.contract.as_str()).collect();
    assert_eq!(priced, ["NIFTY 29 Dec 2026 26100 CE"]);
    desk.end().await;
}

#[tokio::test]
async fn rules_19_and_20_a_broken_connection_comes_back_and_its_prices_are_old_until_then() {
    let desk = Desk::new().await;
    desk.read_master(FileKind::Xts, Segment::NseFo, bought(1, 26000, 130, "TESTM1")).await;
    desk.set_up().await;
    desk.until("a price", |view| view.prices.iter().any(has_price)).await;
    desk.app.clock.advance(Duration::from_secs(5));
    desk.xts.set_away(true);
    let view = desk.until("old", |view| view.prices[0].state.words == "Old").await;
    assert!(has_price(&view.prices[0]), "the last one stays, marked");
    let view = desk.until("no answer", |view| matches!(view.notice, Some(FeedNotice::NoAnswer { .. }))).await;
    assert_eq!((feed_state(&view), view.light.light), ("No answer", Light::Warn));
    desk.xts.set_away(false);
    let view = desk.until("live again", |view| view.prices[0].state.words == "Live").await;
    assert_eq!((view.notice, view.light.light), (None, Light::Ok));
    desk.end().await;
}

#[tokio::test]
async fn rule_19_after_three_ends_the_app_stops_until_a_person_connects_again() {
    let mut desk = Desk::connected().await;
    for ends in 1..=3 {
        desk.xts.take_key(&MARKET_DATA);
        if ends < 3 {
            let log_ins = 1 + ends;
            desk.until("connected again", |view| {
                feed_state(view) == "Connected" && desk.xts.stats().prices_log_ins == log_ins
            })
            .await;
        }
    }
    let view = desk.until("stopped", |view| matches!(view.notice, Some(FeedNotice::Stopped { .. }))).await;
    assert_eq!((feed_state(&view), view.light.light), ("Key used elsewhere", Light::Bad));
    let record = "system | Market Data ended too often | The connection ended three times within 10 minutes";
    assert!(desk.app.records().await.contains(&record.to_owned()), "{:#?}", desk.app.records().await);
    desk.app.clock.advance(Duration::from_secs(300));
    desk.restart().await;
    desk.looks().await;
    assert_eq!(feed_state(&desk.view().await), "Key used elsewhere", "also after a restart");
    desk.feed().log_in(desk.asha).await.unwrap();
    desk.until("connected", is_ready).await;
    desk.end().await;
}

#[tokio::test]
async fn rules_7_and_8_a_refused_key_and_a_log_out_wait_for_a_person() {
    let mut desk = Desk::connected().await;
    desk.feed().log_out(desk.asha).await.unwrap();
    desk.looks().await;
    assert_eq!(desk.xts.stats().streams, 0);
    assert_eq!(feed_state(&desk.view().await), "Logged out");
    desk.feed().log_in(desk.asha).await.unwrap();
    desk.until("connected", is_ready).await;

    desk.xts.set_refused(&MARKET_DATA, true);
    desk.go_to("2026-12-29T08:30").await;
    let view = desk.until("refused", |view| feed_state(view) == "Refused by the broker").await;
    assert!(matches!(view.notice, Some(FeedNotice::KeyRefused { .. })), "{:?}", view.notice);
    let records = desk.app.records().await.len();
    desk.looks().await;
    assert_eq!(desk.app.records().await.len(), records, "the app does not try again");
    desk.end().await;
}

#[tokio::test]
async fn rules_21_and_22_the_list_is_loaded_once_a_day_and_yesterdays_is_never_used() {
    let mut desk = Desk::connected().await;
    let view = desk.instruments(InstrumentsQuery::default()).await;
    assert_eq!((view.total, view.rows.len(), view.day), (257, 200, date(2026, 12, 28)));
    let lists = desk.xts.stats().lists.len();
    desk.restart().await;
    desk.until("connected with the list", is_ready).await;
    desk.looks().await;
    assert_eq!(desk.xts.stats().lists.len(), lists, "the list of today came from the database");

    desk.go_to("2026-12-29T08:10").await;
    let view = desk.until("no list", |view| states(view) == ["Not loaded yet"; 4]).await;
    assert_eq!(view.light.words, "Logs in at 08:30");
    let instruments = desk.instruments(InstrumentsQuery::default()).await;
    assert_eq!((instruments.total, instruments.loaded_at), (0, None));
    desk.xts.set_contracts(contracts_of(date(2026, 12, 29)));
    desk.go_to("2026-12-29T08:30").await;
    desk.until("the list of Tuesday", is_ready).await;
    desk.end().await;
}

#[tokio::test]
async fn rule_21_a_missing_segment_is_asked_for_again_after_two_minutes() {
    let desk = Desk::new().await;
    desk.xts.set_segment_missing("BSEFO", true);
    desk.xts.fail_next(Call::ContractList, Failure::Refused("The list is not ready"), 1);
    desk.set_up().await;
    let view = desk.until("three answers", |view| states(view)[2..] == ["Loaded"; 2]).await;
    assert_eq!(view.lists[0].state.words, "The broker says: “The list is not ready”.");
    assert_eq!(view.lists[1].state.words, "Not in the answer");
    let view = desk.until("connected", |view| feed_state(view) == "Connected").await;
    assert_eq!((view.light.words.as_str(), view.can_load_again), ("Contract list not complete", true));

    let lists = desk.xts.stats().lists.len();
    desk.looks().await;
    assert_eq!(desk.xts.stats().lists.len(), lists, "not before two minutes");
    assert_eq!(code(desk.feed().load_lists(desk.asha).await), "contracts.not_loaded");
    desk.xts.set_segment_missing("BSEFO", false);
    desk.app.clock.advance(Duration::from_secs(121));
    let view = desk.until("all four", |view| states(view) == ALL_LOADED).await;
    assert!(!view.can_load_again);
    desk.end().await;
}

#[tokio::test]
async fn rule_23_a_contract_that_is_not_in_the_list_is_named() {
    let desk = Desk::connected().await;
    let lines = [bought(1, 26000, 130, "TESTM1"), bought(2, 31000, 65, "TESTM1")];
    desk.read_master(FileKind::Xts, Segment::NseFo, lines.concat()).await;
    let view = desk.until("two contracts", |view| view.prices.len() == 2).await;
    let missing = view.prices.iter().find(|row| row.contract.contains("31000")).unwrap();
    assert_eq!((missing.state.light, missing.state.words.as_str()), (Light::Warn, "Not in the list"));
    let view = desk.instruments(InstrumentsQuery { only_held: true, ..InstrumentsQuery::default() }).await;
    assert_eq!(view.not_listed, ["NIFTY 29 Dec 2026 31000 CE"]);
    let row = &view.rows[0];
    assert_eq!((view.found, row.lot, row.held, row.freeze, row.price_step.as_str()), (1, 65, 130, Some(1800), "0.05"));

    let segments = BTreeSet::from([Segment::BseFo]);
    let found = desk.instruments(InstrumentsQuery { text: "sensex 85000".into(), segments, only_held: false }).await;
    assert_eq!((found.found, found.rows[0].lot), (2, 20));
    desk.end().await;
}

#[tokio::test]
async fn rule_23_a_monthly_name_without_a_day_is_read_with_the_list() {
    let desk = Desk::new().await;
    let line =
        |name: &str, order: u32| format!("||||1134396|{name}|B|360|2.35||||28/12/2026|09:15:02|||{order}|||TM01|\r\n");
    let lines = [line("SENSEX26D3185100CE", 1), line("SENSEX26DEC85000CE", 2)];
    desk.read_master(FileKind::Gets, Segment::BseFo, lines.concat()).await;
    let master = desk.app.master(desk.asha).await;
    while master.lines(desk.asha).await.unwrap().is_empty() {
        // Without the list it cannot be read.
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    desk.set_up().await;
    let view = desk.until("both positions", |view| view.prices.len() == 2).await;
    assert_eq!((view.prices[0].contract.as_str(), view.prices[0].held), ("SENSEX 31 Dec 2026 85000 CE", 360));
    assert!(master.lines(desk.asha).await.unwrap().is_empty());
    desk.end().await;
}

#[tokio::test]
async fn a_change_of_the_market_data_log_in_is_tested_first() {
    let desk = Desk::connected().await;
    let version = desk.view().await.feed.unwrap().version;
    let same_key = FeedDraft { key: String::new(), secret: String::new(), version: Some(version), ..draft(&desk.xts) };
    let test = worked(desk.feed().test(desk.asha, &same_key).await.unwrap());
    desk.looks().await;
    assert_eq!(desk.xts.stats().prices_log_ins, 2, "the app waits while the test is open");
    desk.feed().cancel_test(desk.asha, test).await.unwrap();
    desk.until("connected again", is_ready).await;
    let test = worked(desk.feed().test(desk.asha, &same_key).await.unwrap());
    desk.feed().save(desk.asha, &same_key, test).await.unwrap();
    desk.until("connected again", is_ready).await;
    let test = worked(desk.feed().test(desk.asha, &same_key).await.unwrap());
    assert_eq!(code(desk.feed().save(desk.asha, &same_key, test).await), "form.changed_meanwhile");
    desk.end().await;
}

#[tokio::test]
async fn rights_daily_work_connects_and_only_everything_changes_market_data() {
    let desk = Desk::connected().await;
    let vikram = desk.app.add(desk.asha, "vikram", AccessRight::DailyWork).await;
    let meera = desk.app.add(desk.asha, "meera", AccessRight::OnlyLook).await;
    let feed = desk.feed();
    assert!(feed.overview(meera).await.is_ok() && feed.instruments(meera, InstrumentsQuery::default()).await.is_ok());
    feed.log_out(vikram).await.unwrap();
    feed.log_in(vikram).await.unwrap();
    let not_allowed = "access.not_allowed";
    assert_eq!(code(feed.log_out(meera).await), not_allowed);
    assert_eq!(code(feed.log_in(meera).await), not_allowed);
    assert_eq!(code(feed.load_lists(meera).await), not_allowed);
    for person in [vikram, meera] {
        assert_eq!(code(feed.test(person, &draft(&desk.xts)).await), not_allowed);
        assert_eq!(code(feed.save(person, &draft(&desk.xts), uuid::Uuid::new_v4()).await), not_allowed);
    }
    desk.end().await;
}

/// After a restore the row can be of another day than the key: the key of one user, or for one server, is never sent
/// for another one.
#[tokio::test]
async fn rule_4_a_key_is_used_only_for_its_own_user_and_server() {
    let mut desk = Desk::connected().await;
    let moved = FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap();
    let version = Some(desk.view().await.feed.unwrap().version);
    let draft = FeedDraft { key: String::new(), secret: String::new(), version, ..draft(&moved) };
    let test = worked(desk.feed().test(desk.asha, &draft).await.unwrap());
    desk.feed().save(desk.asha, &draft, test).await.unwrap();
    desk.restart().await;
    desk.until("connected to the new server", |view| feed_state(view) == "Connected").await;

    let before = desk.xts.stats().prices_log_ins;
    let back = sqlx::AssertSqlSafe(format!("UPDATE market_data_log_in SET server = '{}'", desk.xts.address()));
    sqlx::raw_sql(back).execute(&mut desk.app.connection().await).await.unwrap();
    desk.restart().await;
    let view = desk.until("refused", |view| view.notice.is_some()).await;
    let Some(FeedNotice::KeyRefused { words }) = &view.notice else { panic!("{view:?}") };
    assert_eq!(words, "The key is not in the key store of the main PC. Type it again under Change.");
    assert_eq!(desk.xts.stats().prices_log_ins, before, "the key of the other server is never sent");
    desk.end().await;
}
