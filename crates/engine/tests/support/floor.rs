//! An office at work, for the tests that need trades of a master at its clients: real trade files, a pretend XTS that
//! gives the prices and the contract list, and pretend orders.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use domain::master_file::{FileKind, file_of_day};
use domain::mirroring::{Product, Segment};
use engine::access::SessionId;
use engine::accounts::LogInTest;
use engine::accounts::forms::{ClientDraft, LogInDraft, RoundingChoice, SizeKind};
use engine::clock::Clock;
use engine::market_data::{FeedDraft, FeedTest};
use engine::mirroring::Mirroring;
use engine::mirroring::view::{DashboardView, OrdersQuery, OrdersView, StepLine};
use engine::problem::Problem;
use engine::problems::view::{ProblemRow, ProblemsQuery};
use engine::status::Light;
use fake_xts::{API_VERSION, DEALER, FakeXts, Listed, MARKET_DATA, contracts_of};
use jiff::civil::date;
use rust_decimal::Decimal;
use sqlx::Row;

use super::{ADMIN_PASSWORD, TestApp, bought, trade_files};

pub fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

pub fn code<T: std::fmt::Debug>(answer: Result<T, Problem>) -> String {
    answer.unwrap_err().code
}

pub fn client(log_in_id: i64, master_id: i64, name: &str, account: &str, times: &str) -> ClientDraft {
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
pub struct Held {
    pub client: String,
    pub strike: i64,
    pub held: i64,
    pub filled: i64,
    pub is_waiting: bool,
}

pub fn held(client: &str, strike: i64, units: i64) -> Held {
    Held { client: client.into(), strike, held: units, filled: units, is_waiting: false }
}

/// An office at work: a master with a trade file, an XTS log in, live prices and the contract list of the day.
pub struct Floor {
    pub app: TestApp,
    pub asha: SessionId,
    pub xts: FakeXts,
    pub log_in: i64,
    pub folder: PathBuf,
    pub file: PathBuf,
    pub trades: u32,
    /// The account of the master.
    pub account: String,
}

impl Floor {
    pub async fn new(clients: &[(&str, &str, &str)]) -> Self {
        Self::with_master("TESTM1", clients).await
    }

    /// The trade files are read for this account.
    pub async fn with_master(account: &str, clients: &[(&str, &str, &str)]) -> Self {
        let (app, asha) = TestApp::with_admin().await;
        let xts = FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap();
        let clock = app.clock.clone();
        xts.set_time_source(move || clock.now());
        let master = app.master(asha).await;
        // Somebody else's trade, as every file of a dealer has them.
        let other = bought(900, 26000, 65, "OTHER1");
        let files = trade_files(FileKind::Xts, account, &[(Segment::NseFo, other)]);
        let folder = PathBuf::from(&files.folder);
        let file = folder.join(file_of_day(FileKind::Xts, Segment::NseFo, date(2026, 12, 28)));
        master.save(asha, &files).await.unwrap();
        let master = app.master_view(asha).await.id;
        let mut floor = Self { app, asha, xts, log_in: 0, folder, file, trades: 0, account: account.into() };
        floor.connect().await;
        for (name, account, times) in clients {
            floor.save_client(&client(floor.log_in, master, name, account, times)).await;
        }
        floor
    }

    /// Running, with these clients.
    pub async fn running(clients: &[(&str, &str, &str)]) -> Self {
        let floor = Self::new(clients).await;
        floor.start().await;
        floor
    }

    pub async fn connect(&mut self) {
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

    pub async fn save_client(&self, draft: &ClientDraft) {
        let accounts = self.app.engine.accounts();
        accounts.test_client(self.asha, draft).await.unwrap();
        accounts.save_client(self.asha, draft).await.unwrap();
        let clients = accounts.overview(self.asha).await.unwrap().clients;
        let id = clients.iter().find(|client| client.name == draft.name).unwrap().id;
        accounts.switch_client(self.asha, id, true).await.unwrap();
    }

    /// Another size for a client, such as "0.5".
    pub async fn resize(&self, name: &str, times: &str) {
        let accounts = self.app.engine.accounts();
        let clients = accounts.overview(self.asha).await.unwrap().clients;
        let now = clients.into_iter().find(|client| client.name == name).unwrap().draft;
        let draft = ClientDraft { size: times.into(), ..now };
        accounts.save_client(self.asha, &draft).await.unwrap();
    }

    /// The last price of a NIFTY call, in paise, known to the app when this returns.
    pub async fn price(&self, strike: i64, paise: i64) {
        let call = nifty_call(strike);
        self.xts.set_price(call.segment, call.number, paise);
        // It comes over the stream, which answers in a moment.
        tokio::time::sleep(Duration::from_millis(150)).await;
    }

    pub fn mirroring(&self) -> &Mirroring {
        self.app.engine.mirroring()
    }

    pub async fn start(&self) {
        let mode = self.mirroring().now(self.asha).await.unwrap().mode;
        self.mirroring().start(self.asha, mode).await.unwrap();
        // The next trade is newer than the start.
        self.app.clock.advance(Duration::from_secs(1));
    }

    pub fn write(&self, line: &str) {
        let mut file = std::fs::OpenOptions::new().append(true).create(true).open(&self.file).unwrap();
        file.write_all(line.as_bytes()).unwrap();
    }

    pub fn line(&mut self, strike: i64, units: i64) -> String {
        self.trades += 1;
        let at = self.app.clock.now().to_zoned_datetime(domain::ist::ist()).strftime("%d %b %Y %H:%M:%S");
        let (side, number) = (if units > 0 { 1 } else { 2 }, self.trades);
        let units = units.abs();
        let account = &self.account;
        format!(
            "{number},11,,NIFTY,29DEC2026,{strike},CE,,,,,,,{side},{units},84.35,,{account},,,,{at},,{number},,,\r\n"
        )
    }

    /// The master trades a NIFTY call: above zero it buys. Waits until the app has worked it out.
    pub async fn trade(&mut self, strike: i64, units: i64) {
        self.app.clock.advance(Duration::from_secs(1));
        let line = self.line(strike, units);
        self.write(&line);
        self.until_read().await;
    }

    pub async fn until_read(&self) {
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

    pub async fn positions(&self) -> Vec<Held> {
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

    pub async fn dashboard(&self) -> DashboardView {
        self.mirroring().dashboard(self.asha).await.unwrap()
    }

    pub async fn orders(&self, text: &str) -> OrdersView {
        let query = OrdersQuery { text: text.into(), ..OrdersQuery::default() };
        self.mirroring().orders(self.asha, &query).await.unwrap()
    }

    /// The newest master trade as "client: result, units, words".
    pub async fn newest(&self) -> Vec<String> {
        lines(&self.orders("").await.steps[0])
    }

    pub async fn open_problems(&self) -> Vec<ProblemRow> {
        let query = ProblemsQuery { only_open: true, before: None };
        self.app.engine.problems().list(self.asha, query).await.unwrap().rows
    }

    pub async fn until_problems(&self, titles: &[&str]) -> Vec<ProblemRow> {
        for _ in 0..400 {
            let open = self.open_problems().await;
            if open.iter().map(|problem| problem.title.as_str()).eq(titles.iter().copied()) {
                return open;
            }
            pause().await;
        }
        panic!("the open problems are {:#?}", self.open_problems().await);
    }

    /// Opens the app in LIVE, with everything that it counts in TEST.
    pub async fn go_live(&mut self) {
        // The app writes its state once more when it closes.
        self.app.engine.shutdown().await;
        let mut conn = self.app.connection().await;
        for change in [
            "ALTER TYPE app_mode ADD VALUE IF NOT EXISTS 'live'",
            "UPDATE client_position SET mode = 'live'",
            "UPDATE mirror_state SET mode = 'live'",
        ] {
            sqlx::raw_sql(change).execute(&mut conn).await.unwrap();
        }
        self.app.engine = engine::start(&self.app.options).await.unwrap();
        self.asha = self.app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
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

pub fn lines(step: &StepLine) -> Vec<String> {
    let line = |result: &engine::mirroring::view::ResultLine| {
        let words = result.words.as_deref().map_or_else(String::new, |words| format!(", {words}"));
        format!("{}: {} {}{words}", result.client, result.mark.words, result.units)
    };
    step.results.iter().map(line).collect()
}

/// The NIFTY call of this strike in the pretend contract list.
pub fn nifty_call(strike: i64) -> Listed {
    let name = format!("|NIFTY26DEC{strike}CE|");
    contracts_of(date(2026, 12, 28)).into_iter().find(|one| one.line.contains(&name)).unwrap()
}

pub async fn pause() {
    tokio::time::sleep(Duration::from_millis(25)).await;
}

pub const KIRAN: (&str, &str, &str) = ("Kiran Rao", "TC0101", "1");
pub const MEERA: (&str, &str, &str) = ("Meera Joshi", "TC0102", "2");
pub const SANJAY: (&str, &str, &str) = ("Sanjay Patel", "TC0103", "0.5");
