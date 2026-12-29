//! An app with an XTS log in, the contract list of the day and a master that is one XTS account, and the pretend XTS
//! behind it.

// Each test file is its own crate and uses part of this, so the rest is unused there.
#![allow(dead_code)]

use std::collections::BTreeSet;
use std::time::Duration;

use domain::mirroring::{Product, Segment};
use engine::access::SessionId;
use engine::accounts::LogInTest;
use engine::accounts::forms::{ClientDraft, LogInDraft, RoundingChoice, SizeKind};
use engine::clock::Clock;
use engine::market_data::{FeedDraft, FeedTest};
use engine::master::Master;
use engine::master::account::view::AccountView;
use engine::master::account::{AccountDraft, Answer, PositionDecision};
use engine::master::view::MasterView;
use engine::problems::view::ProblemsQuery;
use fake_xts::{API_VERSION, DEALER, FakeXts, Key, MARKET_DATA, NSE_CASH, contracts_of};
use jiff::Timestamp;
use jiff::civil::date;

use crate::support::{ADMIN_PASSWORD, TestApp};

/// The XTS account that is the master.
pub const ACCOUNT: &str = "TC0101";

pub fn at_ist(text: &str) -> Timestamp {
    let local: jiff::civil::DateTime = text.parse().unwrap();
    local.to_zoned_datetime(domain::ist::ist()).unwrap().timestamp()
}

/// The number of the NIFTY 26000 call, of the NIFTY future and of a share.
pub fn numbers() -> (u64, u64, u64) {
    let listed = contracts_of(date(2026, 12, 28));
    let find = |text: &str| listed.iter().find(|one| one.line.contains(text)).unwrap().number;
    (
        find("NIFTY26DEC26000CE"),
        find("NIFTY26DECFUT"),
        listed.iter().find(|one| one.segment == NSE_CASH).unwrap().number,
    )
}

/// An app with an admin, the contract list of the day, a dealer's log in and a master without a source.
pub struct Desk {
    pub app: TestApp,
    pub asha: SessionId,
    pub xts: FakeXts,
    pub dealer: i64,
}

impl Desk {
    pub async fn new() -> Self {
        let desk = Self::without_contracts().await;
        desk.load_contracts().await;
        desk
    }

    pub async fn without_contracts() -> Self {
        let (app, asha) = TestApp::with_admin().await;
        let xts = FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap();
        let clock = app.clock.clone();
        xts.set_time_source(move || clock.now());
        app.add_master(asha, "Desk").await;
        let mut desk = Self { app, asha, xts, dealer: 0 };
        desk.dealer = desk.add_log_in("Office dealer", &DEALER).await;
        desk
    }

    pub async fn add_log_in(&self, name: &str, key: &Key) -> i64 {
        let draft = LogInDraft {
            id: None,
            name: name.into(),
            server: self.xts.address(),
            api_version: API_VERSION.into(),
            key: key.key.into(),
            secret: key.secret.into(),
            version: None,
        };
        let accounts = self.app.engine.accounts();
        let LogInTest::Works { id, .. } = accounts.test_log_in(self.asha, &draft).await.unwrap() else {
            panic!("the log in does not work");
        };
        accounts.save_log_in(self.asha, &draft, Some(id)).await.unwrap();
        let view = accounts.overview(self.asha).await.unwrap();
        view.log_ins.into_iter().find(|log_in| log_in.name == name).unwrap().id
    }

    pub async fn load_contracts(&self) {
        let feed = self.app.engine.market_data();
        let draft = FeedDraft {
            server: self.xts.address(),
            key: MARKET_DATA.key.into(),
            secret: MARKET_DATA.secret.into(),
            version: None,
        };
        let FeedTest::Works { id, .. } = feed.test(self.asha, &draft).await.unwrap() else {
            panic!("the prices do not work");
        };
        feed.save(self.asha, &draft, id).await.unwrap();
        self.contracts_are_loaded().await;
    }

    pub async fn contracts_are_loaded(&self) {
        for _ in 0..600 {
            let view = self.app.engine.market_data().overview(self.asha).await.unwrap();
            if view.lists.iter().all(|row| row.state.words == "Loaded") {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the contract list was never loaded");
    }

    pub fn client(&self, name: &str, account: &str, master_id: Option<i64>) -> ClientDraft {
        ClientDraft {
            id: None,
            log_in_id: self.dealer,
            master_id,
            name: name.into(),
            is_pro: false,
            code: account.into(),
            size_kind: SizeKind::Times,
            size: "1".into(),
            rounding: RoundingChoice::Down,
            at_least_one_lot: false,
            largest_position: "1950".into(),
            largest_order: String::new(),
            segments: BTreeSet::from([Segment::NseFo]),
            products: BTreeSet::from([Product::Nrml]),
            other_product: None,
            low_funds: "0".into(),
            version: None,
        }
    }

    /// A client that is switched on follows this master.
    pub async fn follows(&self, master: i64, name: &str, account: &str) {
        let accounts = self.app.engine.accounts();
        let client = self.client(name, account, Some(master));
        accounts.test_client(self.asha, &client).await.unwrap();
        accounts.save_client(self.asha, &client).await.unwrap();
        let view = accounts.overview(self.asha).await.unwrap();
        let id = view.clients.iter().find(|client| client.name == name).unwrap().id;
        accounts.switch_client(self.asha, id, true).await.unwrap();
    }

    /// Mirroring runs in TEST after its check, which says this about the masters' sources.
    pub async fn starts(&self, title: &str, words: &str) {
        let check = self.app.engine.mirroring().start_check(self.asha).await.unwrap();
        assert!(check.can_start, "{check:#?}");
        let source = check.checks.iter().find(|one| one.about == "files").unwrap();
        assert_eq!((source.title, source.mark.words.as_str()), (title, words));
        self.app.engine.mirroring().start(self.asha, engine::platform::config::Mode::Test).await.unwrap();
        self.app.clock.advance(Duration::from_secs(1));
    }

    /// One client that is on follows the master, and mirroring runs in TEST.
    pub async fn mirrors(&self) {
        self.follows(self.master_view().await.id, "Client one", "TC0105").await;
        self.starts("XTS account", "The account is read").await;
    }

    /// What the client got in the call, and whether it only gets smaller until the master is flat.
    pub async fn client_holds(&self) -> Option<(i64, bool)> {
        let mut conn = self.app.connection().await;
        let of_call = "SELECT filled, is_waiting FROM client_position WHERE strike = 26000";
        sqlx::query_as(of_call).fetch_optional(&mut conn).await.unwrap()
    }

    /// Lets the seconds pass until the client holds this.
    pub async fn until_client(&self, expected: (i64, bool)) {
        for tries in 0..200 {
            if self.client_holds().await == Some(expected) {
                return;
            }
            if tries % 20 == 0 {
                self.app.clock.advance(Duration::from_secs(1));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the client holds {:?}, not {expected:?}", self.client_holds().await);
    }

    /// Lets the seconds pass until the problem is on the list of open ones, or is gone from it.
    pub async fn until_problem(&self, title: &str, is_open: bool) {
        for _ in 0..200 {
            let query = ProblemsQuery { only_open: true, before: None };
            let open = self.app.engine.problems().list(self.asha, query).await.unwrap().rows;
            if open.iter().any(|problem| problem.title == title) == is_open {
                return;
            }
            self.app.clock.advance(Duration::from_secs(1));
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("“{title}” is not {}", if is_open { "open" } else { "solved" });
    }

    pub async fn trades_that_wait(&self) -> i64 {
        let mut conn = self.app.connection().await;
        let waiting = "SELECT count(*) FROM master_trade WHERE passed_on_at IS NULL AND withdrawn_at IS NULL";
        sqlx::query_scalar(waiting).fetch_one(&mut conn).await.unwrap()
    }

    pub fn master(&self) -> Master {
        self.app.engine.masters().all().remove(0)
    }

    pub fn draft(&self, account: &str, segments: &[Segment]) -> AccountDraft {
        AccountDraft { log_in_id: self.dealer, account: account.into(), segments: segments.into(), version: None }
    }

    /// With the account set up in all segments and read once.
    pub async fn set_up() -> Self {
        let desk = Self::new().await;
        desk.save().await;
        desk
    }

    pub async fn save(&self) {
        self.master().save_account(self.asha, &self.draft(ACCOUNT, &Segment::ALL)).await.unwrap();
        self.until("the first read", |view| view.last_read_at.is_some()).await;
    }

    pub async fn master_view(&self) -> MasterView {
        self.app.master_view(self.asha).await
    }

    pub async fn view(&self) -> AccountView {
        self.master_view().await.account.expect("the master is an account")
    }

    /// Waits while the clock stands still.
    pub async fn until(&self, what: &str, is_so: impl Fn(&AccountView) -> bool) -> AccountView {
        for _ in 0..200 {
            let view = self.view().await;
            if is_so(&view) {
                return view;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("never: {what}\n{:#?}", self.view().await);
    }

    /// Lets the seconds pass, one after the other, until something shows.
    pub async fn seconds_until(&self, what: &str, is_so: impl Fn(&AccountView) -> bool) -> AccountView {
        for _ in 0..30 {
            self.app.clock.advance(Duration::from_secs(1));
            for _ in 0..20 {
                let view = self.view().await;
                if is_so(&view) {
                    return view;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
        panic!("never: {what}\n{:#?}", self.view().await);
    }

    pub async fn holds(&self, expected: &[&str]) {
        let words = async || -> Vec<String> {
            let rows = self.master().positions(self.asha).await.unwrap();
            rows.iter().map(|row| format!("{} {} {:+}", row.contract, row.product.words(), row.now)).collect()
        };
        for tries in 0..200 {
            if words().await == expected {
                return;
            }
            if tries % 20 == 0 {
                self.app.clock.advance(Duration::from_secs(1));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(words().await, expected);
    }

    pub async fn answer(&self, answer: Answer) {
        let questions = self.view().await.questions;
        let answers: Vec<_> = questions.iter().map(|one| PositionDecision { id: one.id, answer }).collect();
        self.master().decide_positions(self.asha, &answers).await.unwrap();
    }

    /// Later the app has logged the person out.
    pub async fn at(&mut self, time: &str) {
        self.app.clock.advance_to(at_ist(time));
        self.asha = self.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    }

    /// How often the app has logged in to XTS.
    pub async fn log_ins(&self) -> usize {
        self.app.records().await.iter().filter(|one| one.contains("Logged in to XTS")).count()
    }

    pub async fn has_record(&self, words: &str) -> bool {
        self.app.records().await.iter().any(|record| record.contains(words))
    }

    pub async fn restart(&mut self) {
        self.app.restart().await;
        self.asha = self.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    }

    pub async fn end(self) {
        assert!(self.xts.stats().other_calls.is_empty(), "no order call: {:?}", self.xts.stats().other_calls);
        self.app.end().await;
    }
}
