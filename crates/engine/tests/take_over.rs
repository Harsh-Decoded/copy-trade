//! Taking the broker's count of a master over (rules 20 to 23 of part 7), against a real database, made-up trade files
//! and the contract list of a pretend XTS.

mod support;

use std::path::Path;
use std::time::Duration;

use domain::corrections::{MasterDifference, MasterReading, NetPosition};
use domain::master_file::{FileKind, Kind, OptionType, TradedContract, file_of_day};
use domain::mirroring::{Product, Segment};
use domain::rights::AccessRight;
use engine::access::SessionId;
use engine::clock::Clock;
use engine::market_data::{FeedDraft, FeedTest};
use engine::master::{Master, SourceDraft};
use engine::problem::Problem;
use fake_xts::{FakeXts, MARKET_DATA, contracts_of};
use jiff::civil::date;
use jiff::{SignedDuration, Timestamp};
use support::{ADMIN_PASSWORD, TestApp, bought, trade_files};

fn call(strike: i64) -> TradedContract {
    let kind = Kind::Option { expiry: date(2026, 12, 29), strike: strike.into(), option_type: OptionType::Call };
    TradedContract { segment: Segment::NseFo, symbol: "NIFTY".into(), kind }
}

fn differs(strike: i64, counted: i64, at_broker: i64) -> MasterDifference {
    MasterDifference { contract: call(strike), product: Product::Nrml, counted, at_broker }
}

/// The broker's answer, the same for 20 seconds.
fn steady(rows: &[(i64, i64)], now: Timestamp) -> MasterReading {
    let row = |&(strike, units)| NetPosition { contract: call(strike), product: Product::Nrml, units };
    let earlier = now - SignedDuration::from_secs(20);
    let first = MasterReading::new(rows.iter().map(row), earlier, None).unwrap();
    MasterReading::new(rows.iter().map(row), now, Some(&first)).unwrap()
}

fn words(answer: Result<(), Problem>) -> String {
    answer.unwrap_err().detail
}

/// An app whose master bought 130 of the 26000 call today, as the XTS file says.
struct Desk {
    app: TestApp,
    asha: SessionId,
    draft: SourceDraft,
    xts: FakeXts,
}

impl Desk {
    async fn new() -> Self {
        let (app, asha) = TestApp::with_admin().await;
        let xts = FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap();
        let clock = app.clock.clone();
        xts.set_time_source(move || clock.now());
        let draft = trade_files(FileKind::Xts, "TESTM1", &[(Segment::NseFo, bought(1, 26000, 130, "TESTM1"))]);
        app.master(asha).await.save(asha, &draft).await.unwrap();
        let desk = Self { app, asha, draft, xts };
        desk.until("the trade", async || !desk.positions().await.is_empty()).await;
        desk
    }

    /// With the day's contract list, and 20 seconds after the trade was read.
    async fn ready() -> Self {
        let desk = Self::new().await;
        desk.load_list().await;
        desk.app.clock.advance_to(desk.now() + SignedDuration::from_secs(20));
        desk
    }

    async fn load_list(&self) {
        self.connect().await;
        let feed = self.app.engine.market_data();
        let is_loaded = async || {
            let view = feed.overview(self.asha).await.unwrap();
            view.lists.iter().all(|row| row.state.words == "Loaded")
        };
        self.until("the contract list", is_loaded).await;
    }

    async fn connect(&self) {
        let feed = self.app.engine.market_data();
        let draft = FeedDraft {
            server: self.xts.address(),
            key: MARKET_DATA.key.into(),
            secret: MARKET_DATA.secret.into(),
            version: None,
        };
        let FeedTest::Works { id, .. } = feed.test(self.asha, &draft).await.unwrap() else { panic!("it works") };
        feed.save(self.asha, &draft, id).await.unwrap();
    }

    async fn until(&self, what: &str, is_so: impl AsyncFn() -> bool) {
        for _ in 0..400 {
            if is_so().await {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("never: {what}");
    }

    fn now(&self) -> Timestamp {
        self.app.clock.now()
    }

    async fn master(&self) -> Master {
        self.app.master(self.asha).await
    }

    async fn take_over(&self, reading: &MasterReading, confirmed: &[MasterDifference]) -> Result<(), Problem> {
        self.master().await.take_over(self.asha, reading, confirmed).await
    }

    /// Takes over 65 older units of the 26000 call, and 650 sold of the 26100 call that no file holds.
    async fn taken_over(&self) {
        let reading = steady(&[(26000, 195), (26100, -650)], self.now());
        let seen = reading.differences(&self.master().await.counted().await);
        assert_eq!(seen, [differs(26000, 130, 195), differs(26100, 0, -650)]);
        self.take_over(&reading, &seen).await.unwrap();
        assert_eq!(self.positions().await, TAKEN_OVER);
    }

    /// "26000: 65 + 130 = 195": from earlier days, bought today, now.
    async fn positions(&self) -> Vec<String> {
        let rows = self.master().await.positions(self.asha).await.unwrap();
        let strike = |contract: &str| contract.split(' ').nth(4).unwrap().to_owned();
        rows.iter()
            .map(|row| format!("{}: {} + {} = {}", strike(&row.contract), row.earlier_days, row.bought_today, row.now))
            .collect()
    }

    /// Saves the XTS files again with a change.
    async fn save(&self, change: impl FnOnce(&mut SourceDraft)) {
        let mut draft = self.draft.clone();
        let sources = self.app.master_view(self.asha).await.sources;
        draft.version = sources.iter().find(|source| source.kind == draft.kind).map(|source| source.version);
        change(&mut draft);
        self.master().await.save(self.asha, &draft).await.unwrap();
    }

    async fn end(self) {
        assert!(self.xts.stats().other_calls.is_empty(), "no order: {:?}", self.xts.stats().other_calls);
        self.app.end().await;
    }
}

const BY_FILES: [&str; 1] = ["26000: 0 + 130 = 130"];
const TAKEN_OVER: [&str; 2] = ["26000: 65 + 130 = 195", "26100: -650 + 0 = -650"];

#[tokio::test]
async fn rule_22_what_was_taken_over_counts_from_then_on_and_after_a_restart() {
    let mut desk = Desk::ready().await;
    desk.taken_over().await;
    assert_eq!(
        desk.app.last_record().await,
        "asha | Took over a master's positions from the broker | Dealer: \
        NIFTY 29 Dec 2026 26000 CE from 130 to 195; NIFTY 29 Dec 2026 26100 CE from 0 to -650"
    );
    let after = desk.master().await.counted().await;
    assert_eq!(steady(&[(26000, 195), (26100, -650)], desk.now()).differences(&after), []);

    desk.app.restart().await;
    desk.asha = desk.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    assert_eq!(desk.positions().await, TAKEN_OVER);

    // It belongs to this master only.
    let other = desk.app.add_master(desk.asha, "Second").await;
    assert_eq!(other.counted().await, []);
    desk.end().await;
}

#[tokio::test]
async fn rule_23_nothing_is_taken_over_that_was_not_confirmed_or_may_still_change() {
    let desk = Desk::new().await;
    let seen = [differs(26000, 130, 195)];
    let now = desk.now();
    assert!(words(desk.take_over(&steady(&[(26000, 195)], now), &seen).await).contains("contract list is not loaded"));
    desk.load_list().await;
    let just_traded = "The master has just traded. Try again in half a minute.";
    assert_eq!(words(desk.take_over(&steady(&[(26000, 195)], now), &seen).await), just_traded);

    desk.app.clock.advance_to(now + SignedDuration::from_secs(31));
    let not_read = "The master's positions cannot be read from the broker now.";
    assert_eq!(words(desk.take_over(&steady(&[(26000, 195)], now), &seen).await), not_read);
    let changed = "The numbers have changed. Look at the new ones and confirm them.";
    assert_eq!(words(desk.take_over(&steady(&[(26000, 260)], desk.now()), &seen).await), changed);

    let viewer = desk.app.add(desk.asha, "ravi", AccessRight::OnlyLook).await;
    let reading = steady(&[(26000, 195)], desk.now());
    let refused = desk.master().await.take_over(viewer, &reading, &seen).await.unwrap_err();
    assert_eq!(refused.code, "access.not_allowed");

    desk.master().await.switch(desk.asha, FileKind::Xts, false).await.unwrap();
    assert!(words(desk.take_over(&reading, &seen).await).starts_with("No trade files of this master are read"));
    assert_eq!(desk.positions().await, BY_FILES);
    desk.end().await;
}

#[tokio::test]
async fn rule_23_a_file_that_was_written_again_is_decided_about_first() {
    let desk = Desk::ready().await;
    let file = Path::new(&desk.draft.folder).join(file_of_day(FileKind::Xts, Segment::NseFo, date(2026, 12, 28)));
    std::fs::write(file, bought(9, 26200, 65, "TESTM1")).unwrap();
    let is_seen = async || {
        let view = desk.app.master_view(desk.asha).await;
        view.sources[0].segments[0].mark.words.starts_with("Written again")
    };
    desk.until("the file written again", is_seen).await;
    let refused = desk.take_over(&steady(&[(26000, 195)], desk.now()), &[differs(26000, 130, 195)]).await;
    assert!(words(refused).contains("was written again"));
    desk.end().await;
}

#[tokio::test]
async fn rule_23_a_trade_that_still_waits_for_its_expiry_day_would_count_twice() {
    let desk = Desk::new().await;
    // The list of BSE is not there today.
    desk.xts.set_segment_missing("BSEFO", true);
    let line = |name: &str, side: char, order: u32| {
        format!("||||1134396|{name}|{side}|20|2.35||||28/12/2026|09:15:02|||{order}|||TM01|\r\n")
    };
    let lines = line("SENSEX26D3185100CE", 'B', 1) + &line("SENSEX26DEC85000CE", 'S', 2);
    let gets = trade_files(FileKind::Gets, "TM01", &[(Segment::BseFo, lines)]);
    let master = desk.master().await;
    master.save(desk.asha, &gets).await.unwrap();
    desk.until("the line", async || !master.lines(desk.asha).await.unwrap().is_empty()).await;
    desk.connect().await;
    let feed = desk.app.engine.market_data();
    let are_others_loaded = async || {
        let lists = feed.overview(desk.asha).await.unwrap().lists;
        lists.iter().filter(|row| row.state.words == "Loaded").count() == lists.len() - 1
    };
    desk.until("the other lists", are_others_loaded).await;
    desk.app.clock.advance_to(desk.now() + SignedDuration::from_secs(20));

    let sensex = |strike: i64| {
        let kind = Kind::Option { expiry: date(2026, 12, 31), strike: strike.into(), option_type: OptionType::Call };
        TradedContract { segment: Segment::BseFo, symbol: "SENSEX".into(), kind }
    };
    let sold = sensex(85_000);
    let held = [(sold.clone(), -20), (sensex(85_100), 20), (call(26000), 130)];
    let rows = held.map(|(contract, units)| NetPosition { contract, product: Product::Nrml, units });
    let first = MasterReading::new(rows.clone(), desk.now() - SignedDuration::from_secs(20), None);
    let reading = MasterReading::new(rows, desk.now(), first.as_ref()).unwrap();
    let seen = [MasterDifference { contract: sold, product: Product::Nrml, counted: 0, at_broker: -20 }];
    let refused = words(desk.take_over(&reading, &seen).await);
    assert!(refused.starts_with("A trade in SENSEX 31 Dec 2026 85000 CE was read whose expiry day"), "{refused}");
    desk.end().await;
}

#[tokio::test]
async fn rule_22_files_that_are_read_in_another_way_end_it() {
    let desk = Desk::ready().await;
    desk.taken_over().await;
    let master = desk.master().await;

    // The same trades as before: it still holds.
    master.switch(desk.asha, FileKind::Xts, false).await.unwrap();
    master.switch(desk.asha, FileKind::Xts, true).await.unwrap();
    desk.save(|_| {}).await;
    assert_eq!(desk.positions().await, TAKEN_OVER);

    // An earlier day can hold the older trades themselves.
    desk.save(|draft| draft.count_from = date(2026, 12, 24)).await;
    let counts_no_more = "; what was taken over from the broker in 2 contracts counts no more";
    assert!(desk.app.last_record().await.ends_with(counts_no_more));
    assert_eq!(desk.positions().await, BY_FILES);

    // So can the other dealer software's files.
    desk.taken_over().await;
    let gets = trade_files(FileKind::Gets, "TM01", &[(Segment::NseFo, gets_line())]);
    master.save(desk.asha, &gets).await.unwrap();
    assert!(desk.app.last_record().await.ends_with(counts_no_more));
    desk.end().await;
}

/// The trade of the XTS file as GETS writes it.
fn gets_line() -> String {
    "1,11,,NIFTY,29DEC2026,26000,CE,,,,,TM01,,1,130,84.35,,,,,,28 Dec 2026 10:20:05,,7,,,\r\n".to_owned()
}
