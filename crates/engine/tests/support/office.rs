//! An office that is set up piece by piece: a master with a trade file, a pretend XTS for prices and log ins, clients.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use domain::master_file::{FileKind, file_of_day};
use domain::mirroring::{Product, Segment};
use engine::access::SessionId;
use engine::accounts::LogInTest;
use engine::accounts::forms::{ClientDraft, LogInDraft};
use engine::clock::Clock;
use engine::market_data::{FeedDraft, FeedTest};
use engine::status::Light;
use fake_xts::{API_VERSION, DEALER, FakeXts, MARKET_DATA, contracts_of, next};
use jiff::civil::{Weekday, date};

use super::floor::{client, pause};
use super::{TestApp, bought, trade_files};

pub struct Office {
    pub app: TestApp,
    pub asha: SessionId,
    pub xts: FakeXts,
    /// Where the trade files of the first master are.
    folder: PathBuf,
    trades: u32,
}

impl Office {
    /// Nothing is set up yet; the first admin is logged in.
    pub async fn new() -> Self {
        let (app, asha) = TestApp::with_admin().await;
        let xts = FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap();
        let clock = app.clock.clone();
        xts.set_time_source(move || clock.now());
        Self { app, asha, xts, folder: PathBuf::new(), trades: 0 }
    }

    /// Everything is there, with these clients (name, account, times) switched on.
    pub async fn ready(clients: &[(&str, &str, &str)]) -> Self {
        let mut office = Self::new().await;
        office.save_trade_files().await;
        office.save_feed().await;
        office.save_log_in().await;
        for (name, account, times) in clients {
            let id = office.save_client(name, account, times).await;
            office.app.engine.accounts().switch_client(office.asha, id, true).await.unwrap();
        }
        office
    }

    pub async fn save_trade_files(&mut self) {
        // Somebody else's trade, as every file of a dealer has them.
        let files = trade_files(FileKind::Xts, "TESTM1", &[(Segment::NseFo, bought(900, 26000, 65, "OTHER1"))]);
        self.folder = PathBuf::from(&files.folder);
        self.app.master(self.asha).await.save(self.asha, &files).await.unwrap();
    }

    pub async fn save_feed(&self) {
        let feed = self.app.engine.market_data();
        let draft = FeedDraft {
            server: self.xts.address(),
            key: MARKET_DATA.key.into(),
            secret: MARKET_DATA.secret.into(),
            version: None,
        };
        let FeedTest::Works { id, .. } = feed.test(self.asha, &draft).await.unwrap() else { panic!("no prices") };
        feed.save(self.asha, &draft, id).await.unwrap();
        for _ in 0..400 {
            let view = feed.overview(self.asha).await.unwrap();
            if view.light.light == Light::Ok && view.lists.iter().all(|list| list.state.light == Light::Ok) {
                return;
            }
            pause().await;
        }
        panic!("the contract list never came");
    }

    pub async fn save_log_in(&self) {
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
    }

    /// Saves a client of the first master. It is switched off, as every new one.
    pub async fn save_client(&self, name: &str, account: &str, times: &str) -> i64 {
        self.save_client_as(name, account, times, None).await
    }

    /// With `Some`, everything is held as that product, whatever the master does.
    pub async fn save_client_as(&self, name: &str, account: &str, times: &str, product: Option<Product>) -> i64 {
        let accounts = self.app.engine.accounts();
        let log_in = accounts.overview(self.asha).await.unwrap().log_ins[0].id;
        let master = self.app.master_view(self.asha).await.id;
        let draft = ClientDraft { other_product: product, ..client(log_in, master, name, account, times) };
        accounts.test_client(self.asha, &draft).await.unwrap();
        accounts.save_client(self.asha, &draft).await.unwrap();
        let clients = accounts.overview(self.asha).await.unwrap().clients;
        clients.iter().find(|client| client.name == name).unwrap().id
    }

    pub async fn start(&self) {
        let mirroring = self.app.engine.mirroring();
        let mode = mirroring.now(self.asha).await.unwrap().mode;
        mirroring.start(self.asha, mode).await.unwrap();
        // The next trade is newer than the start.
        self.app.clock.advance(Duration::from_secs(1));
    }

    /// The master trades a NIFTY call: above zero it buys. Waits until the app has worked it out.
    pub async fn trade(&mut self, strike: i64, units: i64) {
        self.app.clock.advance(Duration::from_secs(1));
        self.write_trade(strike, units);
        self.until_worked_out().await;
    }

    /// Only the line in the trade file of the day, for a call of the next Tuesday.
    pub fn write_trade(&mut self, strike: i64, units: i64) {
        self.trades += 1;
        let now = self.app.clock.now().to_zoned_datetime(domain::ist::ist());
        let expiry = next(now.date(), Weekday::Tuesday).strftime("%d%b%Y").to_string().to_uppercase();
        let at = now.strftime("%d %b %Y %H:%M:%S");
        let (side, number, units) = (if units > 0 { 1 } else { 2 }, self.trades, units.abs());
        let line = format!(
            "{number},11,,NIFTY,{expiry},{strike},CE,,,,,,,{side},{units},84.35,,TESTM1,,,,{at},,{number},,,\r\n"
        );
        let path = self.folder.join(file_of_day(FileKind::Xts, Segment::NseFo, now.date()));
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
        file.write_all(line.as_bytes()).unwrap();
        // A file that is older than its day is one of another year.
        let since_1970 = Duration::try_from(now.timestamp().as_duration()).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + since_1970).unwrap();
    }

    pub async fn until_worked_out(&self) {
        let mut conn = self.app.connection().await;
        for _ in 0..400 {
            let (read, unsent): (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM master_trade WHERE passed_on_at IS NOT NULL AND withdrawn_at IS NULL), \
                 (SELECT count(*) FROM client_order WHERE ended_at IS NULL)",
            )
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

    /// XTS stops answering while the app runs, after it gave prices.
    pub async fn lose_prices(&self) {
        self.xts.set_away(true);
        for _ in 0..400 {
            if self.app.engine.market_data().overview(self.asha).await.unwrap().light.light != Light::Ok {
                return;
            }
            pause().await;
        }
        panic!("the prices still come");
    }

    pub async fn end(self) {
        assert!(self.xts.stats().other_calls.is_empty(), "no order call: {:?}", self.xts.stats().other_calls);
        self.app.end().await;
    }
}
