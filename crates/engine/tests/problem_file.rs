//! The problem file (part 9, rules 40 to 42), against a real database and a pretend XTS: what is in it, and that no key,
//! password, name of a person or a client, code or server address leaves with it.

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use domain::master_file::FileKind;
use domain::mirroring::{Product, Segment};
use domain::rights::AccessRight;
use engine::access::SessionId;
use engine::accounts::LogInTest;
use engine::accounts::forms::{ClientDraft, LogInDraft, RoundingChoice, SizeKind};
use engine::market_data::{FeedDraft, FeedTest};
use engine::master::MasterChange;
use engine::problem::Problem;
use engine::support::problem_file::{LogsOf, ProblemDraft};
use engine::users::admin::Seen;
use fake_xts::{API_VERSION, DEALER, FakeXts, Key, MARKET_DATA, contracts_of};
use jiff::ToSpan;
use jiff::civil::date;
use serde_json::{Value, json};
use sqlx::Connection;
use support::{ADMIN_PASSWORD, OWN_PASSWORD, TestApp, bought, monday, secret, temporary_folder, trade_files};
use zip::ZipArchive;

struct Desk {
    app: TestApp,
    asha: SessionId,
    xts: FakeXts,
    dealer: i64,
    to: PathBuf,
}

fn draft(words: &str, logs_of: LogsOf) -> ProblemDraft {
    ProblemDraft { words: words.into(), logs_of }
}

fn key_draft(xts: &FakeXts, name: &str, key: &Key) -> LogInDraft {
    LogInDraft {
        id: None,
        name: name.into(),
        server: xts.address(),
        api_version: API_VERSION.into(),
        key: key.key.into(),
        secret: key.secret.into(),
        version: None,
    }
}

/// All tests of one process share the log folder, so each one plants logs of days of its own.
fn plant_log(app: &TestApp, name: &str, text: &str) {
    let path = app.engine.log_folder().join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// What is in a problem file, by the name of the part.
fn parts_of(file: &Path) -> BTreeMap<String, String> {
    let mut zip = ZipArchive::new(File::open(file).unwrap()).unwrap();
    let mut parts = BTreeMap::new();
    for at in 0..zip.len() {
        let mut part = zip.by_index(at).unwrap();
        let mut text = String::new();
        part.read_to_string(&mut text).unwrap();
        parts.insert(part.name().unwrap().into_owned(), text);
    }
    parts
}

/// The first of these texts that is somewhere in the file, in large or small letters.
fn first_in(parts: &BTreeMap<String, String>, texts: &[&str]) -> Option<String> {
    let has = |part: &str, text: &str| part.to_lowercase().contains(&text.to_lowercase());
    let found = |(name, part): (&String, &String)| {
        texts.iter().find(|text| has(part, text)).map(|text| format!("{text} is in {name}"))
    };
    parts.iter().find_map(found)
}

impl Desk {
    /// A dealer's log in, two clients, a master and Market Data.
    async fn new() -> Self {
        let (app, asha) = TestApp::with_admin().await;
        let xts = FakeXts::start(contracts_of(date(2026, 12, 28))).await.unwrap();
        app.add_master(asha, "Corner desk").await;
        let new = key_draft(&xts, "Office dealer", &DEALER);
        let accounts = app.engine.accounts();
        let LogInTest::Works { id, .. } = accounts.test_log_in(asha, &new).await.unwrap() else { panic!("it works") };
        accounts.save_log_in(asha, &new, Some(id)).await.unwrap();
        let dealer = accounts.overview(asha).await.unwrap().log_ins[0].id;
        let feed = FeedDraft {
            server: xts.address(),
            key: MARKET_DATA.key.into(),
            secret: MARKET_DATA.secret.into(),
            version: None,
        };
        let FeedTest::Works { id, .. } = app.engine.market_data().test(asha, &feed).await.unwrap() else {
            panic!("it works")
        };
        app.engine.market_data().save(asha, &feed, id).await.unwrap();
        let desk = Self { app, asha, xts, dealer, to: temporary_folder().join("problem.zip") };
        desk.add_client("Kiran Rao", "TC0101").await;
        desk.add_client("Meena \"Mia\" Shah", "TC0102").await;
        desk
    }

    fn client(&self, name: &str, code: &str) -> ClientDraft {
        ClientDraft {
            id: None,
            log_in_id: self.dealer,
            master_id: None,
            name: name.into(),
            is_pro: false,
            code: code.into(),
            size_kind: SizeKind::Times,
            size: "1.5".into(),
            rounding: RoundingChoice::Down,
            at_least_one_lot: false,
            largest_position: String::new(),
            largest_order: String::new(),
            segments: BTreeSet::from([Segment::NseFo]),
            products: BTreeSet::from([Product::Nrml]),
            other_product: None,
            low_funds: "10000".into(),
            version: None,
        }
    }

    async fn add_client(&self, name: &str, code: &str) {
        let client = self.client(name, code);
        self.app.engine.accounts().test_client(self.asha, &client).await.unwrap();
        self.app.engine.accounts().save_client(self.asha, &client).await.unwrap();
    }

    async fn delete_client(&self, name: &str) {
        let view = self.app.engine.accounts().overview(self.asha).await.unwrap();
        let client = view.clients.into_iter().find(|client| client.name == name).unwrap();
        let version = client.draft.version.unwrap();
        self.app.engine.accounts().delete_client(self.asha, client.id, version).await.unwrap();
    }

    async fn id_of(&self, name: &str) -> i64 {
        let view = self.app.engine.accounts().overview(self.asha).await.unwrap();
        view.clients.into_iter().find(|client| client.name == name).unwrap().id
    }

    fn plant_log(&self, name: &str, text: &str) {
        plant_log(&self.app, name, text);
    }

    async fn save(&self, draft: &ProblemDraft) -> Result<BTreeMap<String, String>, Problem> {
        self.app.engine.save_problem_file(self.asha, draft, &self.to).await?;
        Ok(parts_of(&self.to))
    }

    async fn end(self) {
        assert!(self.xts.stats().other_calls.is_empty(), "no order call: {:?}", self.xts.stats().other_calls);
        self.app.end().await;
    }
}

#[tokio::test]
async fn rule_41_no_name_code_key_or_server_leaves_with_the_file() {
    let desk = Desk::new().await;
    desk.add_client("Former Friend", "TC0103").await;
    desk.delete_client("Former Friend").await;
    let refused = desk.client("Never Saved", "TC9999");
    desk.app.engine.accounts().test_client(desk.asha, &refused).await.unwrap_err();
    desk.plant_log(
        "app.2026-12-27.log",
        "{\"level\":\"WARN\",\"message\":\"TC0101 of Kiran Rao refused by https://xts.example.com:3000/x (203.0.113.7:3000)\"}\n",
    );
    desk.plant_log("database/postgresql-2026-12-27.log", "DETAIL: Key (code)=(TC0102) already exists.\n");
    desk.plant_log("app.2026-12-20.log", "a line of eight days ago\n");

    let words = "Kiran Rao got no order, tc0102 did";
    let parts = desk.save(&draft(words, LogsOf::ThreeDays)).await.unwrap();

    let (kiran, meena) = (desk.id_of("Kiran Rao").await, desk.id_of("Meena \"Mia\" Shah").await);
    let read_me = &parts["read me first.txt"];
    assert!(read_me.contains(&format!("Client {kiran} got no order, Client {meena} did")), "{read_me}");
    let log = &parts["logs/app.2026-12-27.log"];
    let line = format!("Client {kiran} of Client {kiran} refused by https://[server]/x ([server])");
    assert_eq!(log, &format!("{{\"level\":\"WARN\",\"message\":\"{line}\"}}\n"));
    let database_log = &parts["logs/postgresql-2026-12-27.log"];
    assert_eq!(database_log, &format!("DETAIL: Key (code)=(Client {meena}) already exists.\n"));
    assert!(!parts.contains_key("logs/app.2026-12-20.log"), "only the chosen days");

    let password = std::env::var("APP_DB_PASSWORD").unwrap();
    let never = [
        "Kiran Rao",
        "Meena",
        "Mia",
        "Former Friend",
        "Never Saved",
        "Office dealer",
        "Corner desk",
        "TC010",
        "TC9999",
        "DEALTEST",
        "xts.example.com",
        "203.0.113.7",
        DEALER.key,
        DEALER.secret,
        MARKET_DATA.key,
        MARKET_DATA.secret,
        &password,
    ];
    assert_eq!(first_in(&parts, &never), None);
    desk.end().await;
}

#[tokio::test]
async fn rule_40_the_file_has_the_version_the_settings_every_connection_and_the_latest_actions() {
    let desk = Desk::new().await;
    let parts = desk.save(&draft("", LogsOf::Today)).await.unwrap();

    let state: Value = serde_json::from_str(&parts["state.json"]).unwrap();
    assert_eq!(state["app"]["version"], "0.1.0");
    assert_eq!(state["database"]["state"]["state"], "up");
    assert_eq!(state["settings"]["end_of_day"]["report_at"], "16:00");
    assert_eq!(state["settings"]["mirroring"]["limit_percent"], "2");
    assert_eq!((&state["mirroring"]["mode"], &state["mirroring"]["run"]), (&json!("test"), &json!("stopped")));
    assert!(state["problems"]["latest"].is_array());
    assert_eq!(state["accounts"]["log_ins"][0]["state"]["words"], "Logged in");
    assert_eq!(state["accounts"]["clients"].as_array().unwrap().len(), 2);
    assert_eq!(state["accounts"]["clients"][0]["size"], "1.5x");
    assert_eq!(state["masters"].as_array().unwrap().len(), 1);
    assert!(state["market_data"]["feed"].is_object());
    assert!(!parts["state.json"].contains("available"), "no client's money");

    let actions: Vec<Value> = parts["actions.jsonl"].lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let titles: Vec<&str> = actions.iter().map(|action| action["title"].as_str().unwrap()).collect();
    assert!(titles.contains(&"Added a client") && titles.contains(&"Added an XTS log in"), "{titles:?}");
    assert!(actions.is_sorted_by_key(|action| action["at"].as_str().unwrap().to_owned()), "the oldest first");
    assert!(parts["read me first.txt"].contains("Nothing was written."));

    let record = desk.app.rows().await.pop().unwrap();
    assert_eq!((record.title.as_str(), record.details.as_str()), ("Saved a problem file", "Logs of today"));
    desk.end().await;
}

#[tokio::test]
async fn rule_41_a_key_in_a_log_or_in_the_words_means_no_file() {
    let desk = Desk::new().await;
    let typed = desk.save(&draft(&format!("my key is {}", DEALER.key), LogsOf::Today)).await.unwrap_err();
    assert_eq!(typed.field("words"), Some("A key or password of the app is in your words. Take it out."));

    desk.plant_log("app.2026-12-16.log", &format!("said {}\n", MARKET_DATA.secret));
    let refused = desk.save(&draft("", LogsOf::FourteenDays)).await.unwrap_err();
    assert_eq!(refused.code, "problem_file.not_safe");
    assert!(refused.detail.contains("logs/app.2026-12-16.log"), "{}", refused.detail);
    assert!(!refused.detail.contains(MARKET_DATA.secret));
    assert!(!desk.to.exists(), "nothing was written");
    let record = desk.app.rows().await.pop().unwrap();
    assert_eq!((record.title.as_str(), record.reason.as_deref()), ("Problem file refused", Some("not_safe")));
    desk.end().await;
}

#[tokio::test]
async fn rule_41_no_name_of_a_user_or_of_windows_leaves_with_the_file() {
    let desk = Desk::new().await;
    let (users, asha) = (desk.app.engine.users(), desk.asha);
    desk.app.add_only(asha, "neha", AccessRight::OnlyLook).await;
    let seen = desk.app.seen(asha, "neha").await;
    users.change(asha, &seen, "Neha Kulkarni", AccessRight::OnlyLook).await.unwrap();
    let seen = Seen { version: seen.version + 1, ..seen };
    users.change(asha, &seen, "Neha Joshi", AccessRight::OnlyLook).await.unwrap();
    users.delete(asha, &desk.app.seen(asha, "neha").await).await.unwrap();
    desk.app.engine.daily().start_with_windows(asha, true, r"CORNERPC\rakeshj", |_| Ok(())).await.unwrap();
    desk.app.add_only(asha, "vikram", AccessRight::Everything).await;
    users.reset_admin_password("vikram", &secret(OWN_PASSWORD), "Meenal").await.unwrap();
    let folder = format!("{}/x", std::env::home_dir().unwrap().display());
    let line = json!({ "data_dir": folder, "message": "“Neha Kulkarni” of Asha Mehta", "windows_user": "Meenal" });
    desk.plant_log("app.2026-12-26.log", &format!("{line}\n"));

    let parts = desk.save(&draft("Neha Joshi saw it", LogsOf::ThreeDays)).await.unwrap();
    let never = ["Name of neha", "Name of vikram", "Kulkarni", "Joshi", "Asha Mehta", "rakeshj", "CORNERPC", "Meenal"];
    assert_eq!(first_in(&parts, &never), None);
    let actions = &parts["actions.jsonl"];
    assert!(actions.contains("neha: name “User neha” to “User neha”"), "{actions}");
    assert!(actions.contains("For the Windows user [Windows user]"), "{actions}");
    let shown = json!({ "data_dir": "~/x", "message": "“User neha” of User asha", "windows_user": "[Windows user]" });
    assert_eq!(parts["logs/app.2026-12-26.log"], format!("{shown}\n"));
    desk.end().await;
}

#[tokio::test]
async fn rule_41_the_account_of_a_former_master_does_not_leave_with_the_file() {
    let desk = Desk::new().await;
    let accounts = ["OLDDESK1", "OLDDESK2", "OLDDESK3"];
    let text = (1..).zip(accounts).map(|(number, account)| bought(number, 26_000, 65, account)).collect();
    let files = trade_files(FileKind::Xts, accounts[0], &[(Segment::NseFo, text)]);
    let master = desk.app.master(desk.asha).await;
    master.save(desk.asha, &files).await.unwrap();
    // Without a test read, which would write a record of its own with the account.
    for (version, account) in (1..).zip(&accounts[1..]) {
        let change = MasterChange {
            accounts: BTreeMap::from([(FileKind::Xts, (*account).to_owned())]),
            count_from: files.count_from,
            versions: BTreeMap::from([(FileKind::Xts, version)]),
        };
        master.change_master(desk.asha, &change).await.unwrap();
    }

    let parts = desk.save(&draft("", LogsOf::Today)).await.unwrap();
    assert_eq!(first_in(&parts, &["OLDDESK"]), None);
    assert!(parts["actions.jsonl"].contains("the master is now Earlier name "), "{}", parts["actions.jsonl"]);
    desk.end().await;
}

/// The actions, the state and the logs are read while people work on.
#[tokio::test]
async fn rule_41_a_client_who_comes_while_the_file_is_made_is_hidden_too() {
    let desk = Desk::new().await;
    // The lock holds the file up where it reads the problems, which is before it reads the clients.
    let mut other = desk.app.connection().await;
    let mut lock = other.begin().await.unwrap();
    sqlx::raw_sql("LOCK TABLE problem IN ACCESS EXCLUSIVE MODE").execute(&mut *lock).await.unwrap();
    // Inside the transaction of the lock PostgreSQL would show the same moment again and again.
    let mut look = desk.app.connection().await;
    let words = draft("", LogsOf::Today);
    let meanwhile = async {
        let waits = "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname = current_database() \
                     AND wait_event_type = 'Lock' AND query LIKE 'SELECT count(*), count(*) FILTER%')";
        while !sqlx::query_scalar::<_, bool>(waits).fetch_one(&mut look).await.unwrap() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        desk.add_client("Late Comer", "TC0104").await;
        lock.commit().await.unwrap();
    };
    let (parts, ()) = tokio::join!(desk.save(&words), meanwhile);

    let parts = parts.unwrap();
    assert_eq!(first_in(&parts, &["Late Comer", "TC0104"]), None);
    let late = format!("\"Client {}\"", desk.id_of("Late Comer").await);
    assert!(parts["state.json"].contains(&late), "the client is in the file, with a number: {}", parts["state.json"]);
    desk.end().await;
}

#[tokio::test]
async fn after_a_restore_nobody_whom_the_app_forgot_is_in_the_file() {
    let (mut app, _) = TestApp::with_admin().await;
    // Thursday 7 January 2027, 10:40 IST.
    let thursday = monday() + 240.hours();
    app.clock.advance_to(thursday);
    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let name = app.engine.daily().back_up_now(asha).await.unwrap().backups[0].name.clone();
    app.clock.advance_to(thursday + 1.hours());
    app.add_master(asha, "Forgotten desk").await;
    let ravi = app.add(asha, "ravi", AccessRight::Everything).await;
    app.engine.daily().restore(app.engine.users(), ravi, &name, &secret(OWN_PASSWORD)).await.unwrap();
    app.clock.advance_to(thursday + 2.hours());
    app.restart().await;
    let line = |at: &str, message: &str| format!("{}\n", json!({ "message": message, "ts": at }));
    let after = line("2027-01-07T07:10:00.000Z", "Started");
    // Between the restore and the new start the app still works with the database from before.
    let before = ["2027-01-07T05:30:00.000Z", "2027-01-07T06:30:00.000Z"].map(|at| line(at, "Forgotten desk is away"));
    plant_log(&app, "app.2027-01-06.log", &line("2027-01-06T07:00:00.000Z", "Forgotten desk"));
    plant_log(&app, "app.2027-01-07.log", &format!("{}{after}", before.concat()));
    plant_log(&app, "database/postgresql-2027-01-07.log", "DETAIL: Key (name)=(Forgotten desk) already exists.\n");

    let asha = app.log_in("asha", ADMIN_PASSWORD).await.unwrap();
    let to = temporary_folder().join("problem.zip");
    app.engine.save_problem_file(asha, &draft("", LogsOf::ThreeDays), &to).await.unwrap();
    let parts = parts_of(&to);
    assert_eq!(first_in(&parts, &["Forgotten", "Name of ravi"]), None);
    assert!(parts["actions.jsonl"].contains("by User ravi (ravi)"), "{}", parts["actions.jsonl"]);
    assert_eq!(parts["logs/app.2027-01-07.log"], after);
    assert!(!parts.contains_key("logs/app.2027-01-06.log"));
    let read_me = &parts["read me first.txt"];
    assert!(read_me.contains("the app runs on it since 7 Jan 2027, 12:40:00 IST"), "{read_me}");
    app.end().await;
}

#[tokio::test]
async fn only_daily_work_and_everything_save_a_problem_file() {
    let desk = Desk::new().await;
    let see = desk.app.add(desk.asha, "ravi", AccessRight::OnlyLook).await;
    let refused = desk.app.engine.save_problem_file(see, &draft("", LogsOf::Today), &desk.to).await.unwrap_err();
    assert_eq!(refused.code, "access.not_allowed");
    let daily = desk.app.add(desk.asha, "meera", AccessRight::DailyWork).await;
    desk.app.engine.save_problem_file(daily, &draft("", LogsOf::Today), &desk.to).await.unwrap();
    assert!(desk.to.exists());
    desk.end().await;
}
